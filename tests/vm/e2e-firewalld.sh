#!/usr/bin/env bash
# e2e-firewalld.sh — end-to-end test of the firewalld module, executed INSIDE
# the VM (not on the host). Run on fedora (firewalld preinstalled). Applies a
# generated .isetup with [[firewalld.forward]] entries (the traefik case:
# 443 tcp+udp -> 8443, 80 tcp -> 8080) plus reload = true, and asserts the
# runtime firewall now lists the forward ports.
#
# Expects: ~/infinity-setup (binary) and ~/templates/ already copied by
# `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-firewalld
BIN="$HOME/infinity-setup"

rm -rf "$WORK"
mkdir -p "$WORK"

# firewalld is not on the Fedora cloud image: install and start it.
if ! command -v firewall-cmd >/dev/null 2>&1; then
  sudo dnf install -y firewalld >/dev/null
fi
sudo systemctl enable --now firewalld >/dev/null 2>&1 || sudo systemctl start firewalld >/dev/null 2>&1 || true
sudo firewall-cmd --state >/dev/null

cat > "$WORK/firewalld-test.isetup" <<'EOF'
[firewalld]
reload = true

[[firewalld.forward]]
port = 443
proto = "tcp"
to_port = 8443

[[firewalld.forward]]
port = 443
proto = "udp"
to_port = 8443

[[firewalld.forward]]
port = 80
proto = "tcp"
to_port = 8080
EOF

cd "$HOME"
echo "--- check ---"
"$BIN" check "$WORK/firewalld-test.isetup"
echo "--- plan ---"
"$BIN" plan "$WORK/firewalld-test.isetup"
echo "--- apply ---"
"$BIN" apply "$WORK/firewalld-test.isetup"

# The permanent rules were added and reloaded into the runtime config.
# firewall-cmd prints forward ports as port=<p>:proto=<pr>:toport=<tp>:toaddr=
OUT="$(sudo firewall-cmd --list-forward-ports)"
echo "firewall-cmd --list-forward-ports: $OUT"
echo "$OUT" | grep -q 'port=443:proto=tcp:toport=8443' || { echo "missing 443/tcp -> 8443" >&2; exit 1; }
echo "$OUT" | grep -q 'port=443:proto=udp:toport=8443' || { echo "missing 443/udp -> 8443" >&2; exit 1; }
echo "$OUT" | grep -q 'port=80:proto=tcp:toport=8080' || { echo "missing 80/tcp -> 8080" >&2; exit 1; }

# The permanent config carries them too (survives a reload/restart).
sudo firewall-cmd --permanent --list-forward-ports | grep -q 'port=443:proto=tcp:toport=8443'

# Negative: an invalid proto must fail at parse time, before anything runs.
cat > "$WORK/firewalld-bad.isetup" <<'EOF'
[[firewalld.forward]]
port = 443
proto = "sctp"
to_port = 8443
EOF
if "$BIN" check "$WORK/firewalld-bad.isetup" >/dev/null 2>&1; then
  echo "check should have failed on proto=sctp" >&2
  exit 1
fi

echo "E2E_FIREWALLD_OK"
