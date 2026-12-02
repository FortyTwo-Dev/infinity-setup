#!/usr/bin/env bash
# e2e-restic.sh — end-to-end test of the restic module, executed INSIDE the VM
# (not on the host). Initializes a local repository, backs up twice, applies the
# retention/check, asserts the timer, and restores the latest snapshot.
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-restic
DATA="$WORK/data"
REPO="$WORK/repo"
RESTORE="$WORK/restore"
BIN="$HOME/infinity-setup"
PASS=/root/isetup-e2e-restic.pass
PASSWORD=restic-e2e-pass
SERVICE=/etc/systemd/system/restic-e2e.service
TIMER=/etc/systemd/system/restic-e2e.timer

source "$(dirname "$0")/lib.sh"
if ! command -v restic >/dev/null 2>&1; then
  sudo dnf install -y epel-release >/dev/null
  sudo dnf install -y restic >/dev/null
fi

cleanup() {
  sudo systemctl disable --now restic-e2e.timer >/dev/null 2>&1 || true
  sudo systemctl daemon-reload >/dev/null 2>&1 || true
  sudo rm -f "$SERVICE" "$TIMER"
  sudo rm -f "$PASS"
  sudo rm -rf "$WORK"
}
trap cleanup EXIT

cleanup
mkdir -p "$DATA" "$WORK"
printf '%s' "$PASSWORD" | sudo tee "$PASS" >/dev/null
sudo chmod 600 "$PASS"

cat > "$WORK/restic.isetup" <<EOF
[[restic]]
name = "e2e"
repository = "$REPO"
password_file = "$PASS"
paths = ["$DATA"]
exclude = ["*.tmp"]
keep_daily = 2
check = true
schedule = "daily"
EOF

cd "$HOME"
sudo "$BIN" apply "$WORK/restic.isetup" | tee "$WORK/apply1.log"
echo "one" > "$DATA/file.txt"
sudo "$BIN" apply "$WORK/restic.isetup" | tee "$WORK/apply2.log"

echo "two" > "$DATA/file.txt"
echo "ignored" > "$DATA/cache.tmp"
sudo "$BIN" apply "$WORK/restic.isetup" | tee "$WORK/apply3.log"

snapshots="$(sudo restic -r "$REPO" --password-file "$PASS" snapshots --json)"
[ "$(printf '%s' "$snapshots" | grep -o '"short_id"' | wc -l)" = "2" ] ||
  { echo "retention did not keep two snapshots" >&2; exit 1; }

# The immediate backup, retention and check ran.
grep -q 'Forget and prune the restic repository e2e' "$WORK/apply3.log"
grep -q 'Check the restic repository e2e' "$WORK/apply3.log"

# The timer is written and enabled.
test -f "$SERVICE"
test -f "$TIMER"
grep -q 'ExecStart=restic -r ' "$SERVICE"
grep -q 'OnCalendar=daily' "$TIMER"
[ "$(systemctl is-enabled restic-e2e.timer)" = "enabled" ]
[ "$(systemctl is-active restic-e2e.timer)" = "active" ]

# The timer service runs the whole sequence, not just the backup.
sudo systemctl start restic-e2e.service
[ "$(systemctl show -p Result --value restic-e2e.service)" = "success" ]
journalctl -u restic-e2e.service --no-pager -n 80 | tee "$WORK/timer.log"
grep -q 'snapshot' "$WORK/timer.log"
grep -q 'Applying Policy' "$WORK/timer.log"
grep -q 'no errors were found' "$WORK/timer.log"

# Restore the latest snapshot and check the content.
sudo restic -r "$REPO" --password-file "$PASS" restore latest \
  --target "$RESTORE" >/dev/null
RESTORED="$RESTORE$DATA/file.txt"
[ "$(sudo cat "$RESTORED")" = "two" ] ||
  { echo "restore did not return the latest content" >&2; exit 1; }
! sudo test -e "$RESTORE$DATA/cache.tmp" ||
  { echo "the excluded file was restored" >&2; exit 1; }

echo "E2E_RESTIC_OK"
