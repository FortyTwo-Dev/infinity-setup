#!/usr/bin/env bash
# e2e-firewalld.sh — end-to-end test of the firewalld module, executed INSIDE
# the VM (not on the host). Run on fedora (firewalld preinstalled). Applies a
# generated .isetup with an add-port entry plus [[firewalld.forward]] entries
# (the traefik case: 443 tcp+udp -> 8443, 80 tcp -> 8080) and reload = true,
# then asserts the runtime firewall lists the port and the forward ports.
# Negative cases: an unknown verb and an invalid proto must fail at `check`.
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
add-port = ["9090/tcp"]
add-rich-rule = ["rule family=ipv4 source address=10.0.0.0/8 accept"]
query-port = ["9090/tcp"]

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
"$BIN" apply "$WORK/firewalld-test.isetup" | tee "$WORK/apply.log"
grep -qx 'yes' "$WORK/apply.log" ||
  { echo "the query-port output does not contain yes" >&2; exit 1; }

# The permanent rules were added and reloaded into the runtime config.
# firewall-cmd prints forward ports as port=<p>:proto=<pr>:toport=<tp>:toaddr=
OUT="$(sudo firewall-cmd --list-forward-ports)"
echo "firewall-cmd --list-forward-ports: $OUT"
echo "$OUT" | grep -q 'port=443:proto=tcp:toport=8443' || { echo "missing 443/tcp -> 8443" >&2; exit 1; }
echo "$OUT" | grep -q 'port=443:proto=udp:toport=8443' || { echo "missing 443/udp -> 8443" >&2; exit 1; }
echo "$OUT" | grep -q 'port=80:proto=tcp:toport=8080' || { echo "missing 80/tcp -> 8080" >&2; exit 1; }

# The permanent config carries them too (survives a reload/restart).
sudo firewall-cmd --permanent --list-forward-ports | grep -q 'port=443:proto=tcp:toport=8443'

# A list verb renders one command per entry: 9090/tcp is open at runtime.
PORTS="$(sudo firewall-cmd --list-ports)"
echo "firewall-cmd --list-ports: $PORTS"
echo "$PORTS" | grep -q '9090/tcp' || { echo "missing 9090/tcp" >&2; exit 1; }
sudo firewall-cmd --permanent --list-ports | grep -q '9090/tcp'

# The rich rule contains spaces and must reach firewall-cmd as one argument;
# the tokenizer keeps the quoted value whole (ADR-0013).
RULES="$(sudo firewall-cmd --list-rich-rules)"
echo "firewall-cmd --list-rich-rules: $RULES"
echo "$RULES" | grep -q '10.0.0.0/8' || { echo "missing rich rule 10.0.0.0/8" >&2; exit 1; }
sudo firewall-cmd --permanent --list-rich-rules | grep -q '10.0.0.0/8'

# Negative: an unknown verb must fail against the contract, before anything
# runs, and the error lists the known verbs.
cat > "$WORK/firewalld-unknown-verb.isetup" <<'EOF'
[firewalld]
add-por = ["9090/tcp"]
EOF
if "$BIN" check "$WORK/firewalld-unknown-verb.isetup" > "$WORK/unknown-verb.log" 2>&1; then
  echo "check should have failed on the unknown verb add-por" >&2
  exit 1
fi
grep -q 'add-por' "$WORK/unknown-verb.log" || { echo "error should name the unknown verb" >&2; exit 1; }
grep -q 'known verbs' "$WORK/unknown-verb.log" || { echo "error should list the known verbs" >&2; exit 1; }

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
