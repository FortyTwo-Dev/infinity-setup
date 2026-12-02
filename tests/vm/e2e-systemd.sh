#!/usr/bin/env bash
# e2e-systemd.sh — end-to-end test of the systemd module, executed INSIDE the
# VM (not on the host). Installs a native test socket unit for the user
# manager, applies a generated .isetup with a [systemd] section (reload +
# enable + start + restart), and asserts the unit is active, enabled and
# listening. Negative cases assert that an unknown verb (typo) fails check
# and that starting a missing unit fails the apply.
#
# Expects: ~/infinity-setup (binary) and ~/templates/ already copied by
# `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-systemd
BIN="$HOME/infinity-setup"

rm -rf "$WORK"
mkdir -p "$WORK" "$HOME/.config/systemd/user"

# Rootless user units need the user manager running without a login session.
sudo loginctl enable-linger "$USER" >/dev/null 2>&1 || true

# A test socket unit managed by the user manager (same pattern as the quadlet
# e2e: a native unit in ~/.config/systemd/user/), plus its triggered service —
# systemd refuses to start a socket whose service unit is not loaded.
cat > "$HOME/.config/systemd/user/e2e-test.socket" <<'EOF'
[Unit]
Description=e2e systemd module test socket
[Socket]
ListenStream=18080
[Install]
WantedBy=sockets.target
EOF
cat > "$HOME/.config/systemd/user/e2e-test.service" <<'EOF'
[Unit]
Description=e2e systemd module test service
[Service]
ExecStart=/usr/bin/sleep infinity
EOF

cat > "$WORK/systemd-test.isetup" <<'EOF'
[systemd]
reload = true
enable = ["e2e-test.socket"]
start = ["e2e-test.socket"]
restart = ["e2e-test.socket"]
is-active = ["e2e-test.socket"]
is-enabled = ["e2e-test.socket"]
EOF

cd "$HOME"
echo "--- check ---"
"$BIN" check "$WORK/systemd-test.isetup"
echo "--- plan ---"
"$BIN" plan "$WORK/systemd-test.isetup"
echo "--- apply ---"
"$BIN" apply "$WORK/systemd-test.isetup"

echo "--- apply (second run) ---"
"$BIN" apply "$WORK/systemd-test.isetup" | tee "$WORK/second.log"
grep -q 'Enable user units (skipped: guard is satisfied)' "$WORK/second.log" ||
  { echo "the second apply did not skip the enable" >&2; exit 1; }
grep -q 'Start user units (skipped: guard is satisfied)' "$WORK/second.log" ||
  { echo "the second apply did not skip the start" >&2; exit 1; }
grep -qx 'active' "$WORK/second.log" ||
  { echo "the status output does not contain active" >&2; exit 1; }
grep -qx 'enabled' "$WORK/second.log" ||
  { echo "the status output does not contain enabled" >&2; exit 1; }

# The module reloaded the user manager, enabled the unit, and started (then
# restarted) it.
systemctl --user is-active e2e-test.socket
systemctl --user is-enabled e2e-test.socket
ss -ltn | grep ':18080'

# Negative: an unknown verb (typo `enabel`) must fail check before anything
# runs (ADR-0009 contract validation).
cat > "$WORK/systemd-typo.isetup" <<'EOF'
[systemd]
enabel = ["x.service"]
EOF
if "$BIN" check "$WORK/systemd-typo.isetup" >/dev/null 2>&1; then
  echo "check should have failed on the unknown verb 'enabel'" >&2
  exit 1
fi

# Negative: starting a unit that does not exist must fail the apply.
cat > "$WORK/systemd-bad.isetup" <<'EOF'
[systemd]
start = ["does-not-exist.service"]
EOF
if "$BIN" apply "$WORK/systemd-bad.isetup" >/dev/null 2>&1; then
  echo "apply should have failed on a missing unit" >&2
  exit 1
fi

# Cleanup.
systemctl --user stop e2e-test.socket >/dev/null 2>&1 || true
systemctl --user disable e2e-test.socket >/dev/null 2>&1 || true
rm -f "$HOME/.config/systemd/user/e2e-test.socket" "$HOME/.config/systemd/user/e2e-test.service"

echo "E2E_SYSTEMD_OK"
