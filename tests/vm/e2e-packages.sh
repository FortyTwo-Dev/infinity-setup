#!/usr/bin/env bash
# e2e-packages.sh — repository enablement on Rocky. Removes EPEL, disables CRB,
# then applies a manifest that enables both and installs htop from EPEL.
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-packages
BIN="$HOME/infinity-setup"

source "$(dirname "$0")/lib.sh"

cleanup() {
  sudo dnf remove -y htop >/dev/null 2>&1 || true
  sudo dnf remove -y epel-release >/dev/null 2>&1 || true
  sudo dnf config-manager --set-disabled crb >/dev/null 2>&1 || true
  rm -rf "$WORK"
}
trap cleanup EXIT

cleanup
mkdir -p "$WORK"

cat > "$WORK/packages.isetup" <<'EOF'
[packages]
install = ["htop"]

[[packages.repo]]
kind = "epel"

[[packages.repo]]
kind = "crb"
EOF

cd "$HOME"
echo "--- check ---"
"$BIN" check "$WORK/packages.isetup"
echo "--- plan ---"
"$BIN" plan "$WORK/packages.isetup"
echo "--- apply ---"
"$BIN" apply "$WORK/packages.isetup" | tee "$WORK/apply.log"

rpm -q epel-release >/dev/null
rpm -q htop >/dev/null
dnf repolist --enabled | grep -q crb ||
  { echo "the CRB repository is not enabled" >&2; exit 1; }

echo "E2E_PACKAGES_OK"
