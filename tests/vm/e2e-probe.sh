#!/usr/bin/env bash
# e2e-probe.sh — end-to-end test of the probe module, executed INSIDE the VM
# (not on the host). Starts a native user socket and a local HTTP server, then
# applies a manifest whose [[probe]] entries verify them (systemd, tcp, http,
# dns). Negative cases assert that an apply fails on a closed port, an inactive
# unit and an HTTP error, and names the failing probe.
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-probe
BIN="$HOME/infinity-setup"

source "$(dirname "$0")/lib.sh"
ensure_cmd python3
ensure_cmd curl
ensure_cmd openssl
HTTP_PORT=18790
SOCKET_PORT=18791
DELAYED_PORT=18792
TLS_PORT=18843

rm -rf "$WORK"
mkdir -p "$WORK/www" "$HOME/.config/systemd/user"
echo "ok" > "$WORK/www/health"

cleanup() {
  systemctl --user stop probeapp.service probeapp.socket >/dev/null 2>&1 || true
  kill "$(cat "$WORK/http.pid" 2>/dev/null)" >/dev/null 2>&1 || true
  kill "$(cat "$WORK/delayed.pid" 2>/dev/null)" >/dev/null 2>&1 || true
  kill "$(cat "$WORK/tls.pid" 2>/dev/null)" >/dev/null 2>&1 || true
}
trap cleanup EXIT

# Rootless user units need the user manager running without a login session.
sudo loginctl enable-linger "$USER" >/dev/null 2>&1 || true

# A socket needs the service it triggers to be loaded, or systemd refuses to
# start it.
cat > "$HOME/.config/systemd/user/probeapp.socket" <<EOF
[Unit]
Description=e2e probe socket
[Socket]
ListenStream=$SOCKET_PORT
[Install]
WantedBy=sockets.target
EOF
cat > "$HOME/.config/systemd/user/probeapp.service" <<'EOF'
[Unit]
Description=e2e probe service
[Service]
ExecStart=/usr/bin/sleep infinity
EOF
systemctl --user daemon-reload
# A previous interrupted run may have left the service active through the
# socket; stop both before starting the socket again.
systemctl --user stop probeapp.service probeapp.socket >/dev/null 2>&1 || true
systemctl --user reset-failed probeapp.service probeapp.socket >/dev/null 2>&1 || true
systemctl --user start probeapp.socket

(cd "$WORK/www" && python3 -m http.server "$HTTP_PORT" --bind 127.0.0.1 >/dev/null 2>&1 & echo $! > "$WORK/http.pid")
for _ in $(seq 1 50); do
  curl --silent --fail "http://127.0.0.1:$HTTP_PORT/health" >/dev/null 2>&1 && break
  sleep 0.1
done
curl --silent --fail "http://127.0.0.1:$HTTP_PORT/health" >/dev/null ||
  { echo "the local HTTP server did not start" >&2; exit 1; }

# A server that becomes ready a couple of seconds after the probe starts.
( sleep 2; cd "$WORK/www" && exec python3 -m http.server "$DELAYED_PORT" --bind 127.0.0.1 ) >/dev/null 2>&1 &
echo $! > "$WORK/delayed.pid"

# A local TLS endpoint with a certificate valid for two days.
mkdir -p "$WORK/tls"
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$WORK/tls/key.pem" \
  -out "$WORK/tls/cert.pem" -days 2 -subj "/CN=localhost" \
  -addext "subjectAltName=DNS:localhost" >/dev/null 2>&1
( exec openssl s_server -accept "$TLS_PORT" -cert "$WORK/tls/cert.pem" \
  -key "$WORK/tls/key.pem" -www -quiet ) >/dev/null 2>&1 &
echo $! > "$WORK/tls.pid"
for _ in $(seq 1 50); do
  timeout 2 openssl s_client -connect "127.0.0.1:$TLS_PORT" \
    -CAfile "$WORK/tls/cert.pem" -verify_return_error </dev/null >/dev/null 2>&1 && break
  sleep 0.1
done
timeout 2 openssl s_client -connect "127.0.0.1:$TLS_PORT" \
  -CAfile "$WORK/tls/cert.pem" -verify_return_error </dev/null >/dev/null 2>&1 ||
  { echo "the local TLS server did not start" >&2; exit 1; }

cat > "$WORK/probe-test.isetup" <<EOF
[[probe]]
kind = "systemd"
unit = "probeapp.socket"

[[probe]]
kind = "tcp"
host = "127.0.0.1"
port = $SOCKET_PORT

[[probe]]
kind = "tcp"
host = "127.0.0.1"
port = $HTTP_PORT
timeout = 2

[[probe]]
kind = "http"
url = "http://127.0.0.1:$HTTP_PORT/health"
timeout = 2

[[probe]]
kind = "dns"
name = "localhost"

[[probe]]
kind = "tcp"
host = "127.0.0.1"
port = $DELAYED_PORT
timeout = 1
retries = 5
delay = 1

[[probe]]
kind = "tls"
host = "127.0.0.1"
port = $TLS_PORT
servername = "localhost"
cacert = "$WORK/tls/cert.pem"
timeout = 2
min_days = 1
retries = 3
delay = 1

[[probe]]
kind = "http"
url = "https://localhost:$TLS_PORT/"
cacert = "$WORK/tls/cert.pem"
timeout = 2
retries = 3
delay = 1
EOF

cd "$HOME"
echo "--- check ---"
"$BIN" check "$WORK/probe-test.isetup"
echo "--- plan ---"
PLAN="$("$BIN" plan "$WORK/probe-test.isetup")"
echo "$PLAN"
grep -q 'probe tcp 127.0.0.1:'"$HTTP_PORT" <<<"$PLAN" ||
  { echo "the plan does not show the tcp probe" >&2; exit 1; }
echo "--- apply ---"
"$BIN" apply "$WORK/probe-test.isetup" | tee "$WORK/apply.log"
grep -q 'retrying in 1s' "$WORK/apply.log" ||
  { echo "the delayed probe did not retry" >&2; exit 1; }

# Negative: a closed port fails the run and names the probe.
cat > "$WORK/closed-port.isetup" <<'EOF'
[[probe]]
kind = "tcp"
host = "127.0.0.1"
port = 18799
timeout = 1
retries = 0
EOF
if "$BIN" apply "$WORK/closed-port.isetup" > "$WORK/closed.log" 2>&1; then
  echo "apply should have failed on a closed port" >&2
  exit 1
fi
grep -q '18799' "$WORK/closed.log" ||
  { echo "the failure does not name the port" >&2; exit 1; }

# Negative: an inactive unit fails the run.
cat > "$WORK/inactive-unit.isetup" <<'EOF'
[[probe]]
kind = "systemd"
unit = "no-such-e2e.service"
retries = 0
EOF
if "$BIN" apply "$WORK/inactive-unit.isetup" > "$WORK/inactive.log" 2>&1; then
  echo "apply should have failed on an inactive unit" >&2
  exit 1
fi
grep -q 'no-such-e2e.service' "$WORK/inactive.log" ||
  { echo "the failure does not name the unit" >&2; exit 1; }

# Negative: an HTTP error status (404) fails the run (curl --fail).
cat > "$WORK/http-404.isetup" <<EOF
[[probe]]
kind = "http"
url = "http://127.0.0.1:$HTTP_PORT/missing"
timeout = 2
retries = 0
EOF
if "$BIN" apply "$WORK/http-404.isetup" > "$WORK/http.log" 2>&1; then
  echo "apply should have failed on a 404" >&2
  exit 1
fi

# Negative: a certificate that expires too soon fails the TLS probe.
cat > "$WORK/tls-expiry.isetup" <<EOF
[[probe]]
kind = "tls"
host = "127.0.0.1"
port = $TLS_PORT
servername = "localhost"
cacert = "$WORK/tls/cert.pem"
timeout = 2
min_days = 3
retries = 0
EOF
if "$BIN" apply "$WORK/tls-expiry.isetup" > "$WORK/tls-expiry.log" 2>&1; then
  echo "apply should have failed on the certificate expiry" >&2
  exit 1
fi
grep -q 'expires within 3 days' "$WORK/tls-expiry.log" ||
  { echo "the failure does not report the expiry" >&2; exit 1; }

echo "E2E_PROBE_OK"
