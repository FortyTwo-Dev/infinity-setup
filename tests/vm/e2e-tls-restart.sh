#!/usr/bin/env bash
# e2e-tls-restart.sh — a TLS consumer is restarted only when the certificate is
# written. Creates a user service, generates a leaf with `restart`, checks the
# service PID changes on creation and after a forced renewal, and stays the same
# on a no-op re-apply.
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-tls-restart
DIR="$HOME/isetup-e2e-tls-restart"
BIN="$HOME/infinity-setup"
UNIT="$HOME/.config/systemd/user/tls-e2e.service"
LEAF="$DIR/leaf.crt"

source "$(dirname "$0")/lib.sh"
ensure_cmd openssl

cleanup() {
  systemctl --user stop tls-e2e.service >/dev/null 2>&1 || true
  systemctl --user daemon-reload >/dev/null 2>&1 || true
  rm -f "$UNIT"
  rm -rf "$DIR" "$WORK"
}
trap cleanup EXIT

cleanup
mkdir -p "$WORK" "$HOME/.config/systemd/user"
sudo loginctl enable-linger "$USER" >/dev/null 2>&1 || true

cat > "$WORK/service.isetup" <<EOF
[[file]]
dest = "$UNIT"
content = """
[Unit]
Description=e2e TLS consumer
[Service]
ExecStart=/usr/bin/sleep infinity
[Install]
WantedBy=default.target
"""

[systemd]
reload = true
start = ["tls-e2e.service"]
EOF

cat > "$WORK/tls.isetup" <<EOF
[[tls]]
kind = "root"
name = "restart-root"
dir = "$DIR"
days = 3650

[[tls]]
kind = "leaf"
name = "leaf"
dir = "$DIR"
ca = "restart-root"
common_name = "traefik.atnasuite.internal"
san = ["DNS:traefik.atnasuite.internal"]
days = 40
renew_days = 30
restart = ["tls-e2e.service"]
EOF

cd "$HOME"
"$BIN" apply "$WORK/service.isetup"
pid_before="$(systemctl --user show -p MainPID --value tls-e2e.service)"
[ "$pid_before" != "0" ]

echo "--- first TLS apply restarts the consumer ---"
"$BIN" apply "$WORK/tls.isetup" | tee "$WORK/apply1.log"
pid_created="$(systemctl --user show -p MainPID --value tls-e2e.service)"
[ "$pid_created" != "$pid_before" ] ||
  { echo "the consumer was not restarted when the certificate was created" >&2; exit 1; }

echo "--- a converged apply does not restart ---"
"$BIN" apply "$WORK/tls.isetup" | tee "$WORK/apply2.log"
grep -q 'Restart consumers after a certificate change for leaf (skipped: nothing changed)' "$WORK/apply2.log" ||
  { echo "the restart was not skipped on a converged apply" >&2; exit 1; }
pid_converged="$(systemctl --user show -p MainPID --value tls-e2e.service)"
[ "$pid_converged" = "$pid_created" ]

# Force a renewal: replace the leaf with a certificate that expires tomorrow.
echo "--- a renewed certificate restarts the consumer ---"
openssl req -new -key "$DIR/leaf.key" -subj "/CN=traefik.atnasuite.internal" \
  -addext "subjectAltName=DNS:traefik.atnasuite.internal" \
  -out "$WORK/short.csr" >/dev/null 2>&1
openssl x509 -req -in "$WORK/short.csr" -CA "$DIR/restart-root.crt" \
  -CAkey "$DIR/restart-root.key" -CAcreateserial -days 1 -sha256 \
  -copy_extensions copy -out "$LEAF" >/dev/null 2>&1
chmod 644 "$LEAF"
"$BIN" apply "$WORK/tls.isetup" | tee "$WORK/apply3.log"
pid_renewed="$(systemctl --user show -p MainPID --value tls-e2e.service)"
[ "$pid_renewed" != "$pid_converged" ] ||
  { echo "the consumer was not restarted after the renewal" >&2; exit 1; }
openssl x509 -in "$LEAF" -noout -checkend 2592000

echo "E2E_TLS_RESTART_OK"
