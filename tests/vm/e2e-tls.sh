#!/usr/bin/env bash
# e2e-tls.sh — end-to-end test of the TLS module, executed INSIDE the VM (not
# on the host). Generates a root CA and a leaf, checks the key modes, the SAN
# and the chain, installs the root in the system trust store, probes the leaf
# with the CA, then replaces the leaf with a short-lived certificate and checks
# that a re-apply renews it.
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-tls
DIR=/etc/isetup-e2e-tls
BIN="$HOME/infinity-setup"
ANCHOR=/etc/pki/ca-trust/source/anchors/e2e-root.crt
PORT=18844

source "$(dirname "$0")/lib.sh"
ensure_cmd openssl

cleanup() {
  if [ -f "$WORK/tls.pid" ]; then
    sudo kill "$(cat "$WORK/tls.pid")" >/dev/null 2>&1 || true
  fi
  sudo pkill -f "s_server -accept $PORT" >/dev/null 2>&1 || true
  sudo rm -f "$ANCHOR"
  sudo update-ca-trust >/dev/null 2>&1 || true
  sudo rm -rf "$DIR"
  rm -rf "$WORK"
}
trap cleanup EXIT

cleanup
mkdir -p "$WORK"

cat > "$WORK/tls.isetup" <<EOF
[[tls]]
kind = "root"
name = "e2e-root"
dir = "$DIR"
days = 3650
trust = true

[[tls]]
kind = "leaf"
name = "e2e-leaf"
dir = "$DIR"
ca = "e2e-root"
common_name = "localhost"
san = ["DNS:localhost", "IP:127.0.0.1"]
days = 40
renew_days = 30
EOF

cd "$HOME"
echo "--- check does not write ---"
"$BIN" check "$WORK/tls.isetup"
test ! -e "$DIR"

echo "--- apply ---"
sudo "$BIN" apply "$WORK/tls.isetup" | tee "$WORK/apply.log"

test -f "$DIR/e2e-root.crt"
test -f "$DIR/e2e-root.key"
test -f "$DIR/e2e-leaf.crt"
test -f "$DIR/e2e-leaf.key"
[ "$(stat -c %a "$DIR/e2e-root.key")" = "600" ]
[ "$(stat -c %a "$DIR/e2e-leaf.key")" = "600" ]
[ "$(stat -c %a "$DIR/e2e-leaf.crt")" = "644" ]
openssl verify -CAfile "$DIR/e2e-root.crt" "$DIR/e2e-leaf.crt"
openssl x509 -in "$DIR/e2e-leaf.crt" -noout -checkend 2592000
openssl x509 -in "$DIR/e2e-leaf.crt" -noout -ext subjectAltName |
  grep -q 'DNS:localhost'

# The root is in the Fedora/Rocky trust bundle.
test -f "$ANCHOR"
openssl verify -CAfile /etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem \
  "$DIR/e2e-leaf.crt"

# A TLS probe trusts the generated root and verifies the leaf hostname.
sudo openssl s_server -accept "$PORT" -cert "$DIR/e2e-leaf.crt" \
  -key "$DIR/e2e-leaf.key" -www -quiet >/dev/null 2>&1 &
echo $! > "$WORK/tls.pid"
sleep 1
cat > "$WORK/probe.isetup" <<EOF
[[probe]]
kind = "tls"
host = "127.0.0.1"
port = $PORT
servername = "localhost"
cacert = "$DIR/e2e-root.crt"
min_days = 1
timeout = 3
EOF
sudo "$BIN" apply "$WORK/probe.isetup" | tee "$WORK/probe.log"
sudo kill "$(cat "$WORK/tls.pid")" >/dev/null 2>&1 || true
rm -f "$WORK/tls.pid"

# Replace the leaf with a certificate that expires tomorrow; the re-apply must
# renew it (the guard checks the remaining validity).
SUDO_LEAF="$DIR/e2e-leaf.crt"
sudo openssl req -new -key "$DIR/e2e-leaf.key" -subj "/CN=localhost" \
  -addext "subjectAltName=DNS:localhost" -out "$WORK/short.csr" >/dev/null 2>&1
sudo openssl x509 -req -in "$WORK/short.csr" -CA "$DIR/e2e-root.crt" \
  -CAkey "$DIR/e2e-root.key" -CAcreateserial -days 1 -sha256 \
  -copy_extensions copy -out "$SUDO_LEAF" >/dev/null 2>&1
sudo chmod 644 "$SUDO_LEAF"
if openssl x509 -in "$SUDO_LEAF" -noout -checkend 2592000 >/dev/null 2>&1; then
  echo "the short certificate should not pass the 30-day check" >&2
  exit 1
fi

echo "--- re-apply renews the short leaf ---"
sudo "$BIN" apply "$WORK/tls.isetup" | tee "$WORK/apply2.log"
openssl x509 -in "$SUDO_LEAF" -noout -checkend 2592000 ||
  { echo "the leaf was not renewed" >&2; exit 1; }

echo "E2E_TLS_OK"
