#!/usr/bin/env bash
# e2e-preflight.sh — end-to-end test of the multi-manifest preflight, executed
# INSIDE the VM (not on the host). A later manifest with a broken template must
# abort before the first manifest applies anything. A later manifest may target
# an account the first manifest creates: validation uses a synthetic target,
# then the apply pass resolves the real account.
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-preflight
BIN="$HOME/infinity-setup"
TARGET=preflighttarget
TARGET_UID=4722
TARGET_HOME="/home/$TARGET"
APP=preflightapp
UNIT="/etc/containers/systemd/users/$TARGET_UID/$APP.container"

cleanup() {
  sudo loginctl disable-linger "$TARGET" >/dev/null 2>&1 || true
  sudo userdel -r "$TARGET" >/dev/null 2>&1 || true
  sudo rm -f "$UNIT"
  sudo rmdir "/etc/containers/systemd/users/$TARGET_UID" 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

cleanup
sudo rm -rf "$WORK"
mkdir -p "$WORK"

# --- a later invalid template aborts before the first manifest runs ---
cat > "$WORK/first.isetup" <<EOF
[[command]]
description = "Create the marker"
argv = ["/usr/bin/touch", "$WORK/marker"]
EOF
cat > "$WORK/broken.isetup" <<'EOF'
[[quadlet]]
name = "broken"
template = "missing-preflight.unit"
image = "docker.io/library/alpine@sha256:0123456789abcdef"
EOF

cd "$HOME"
echo "--- negative: a later invalid template ---"
if "$BIN" apply "$WORK/first.isetup" "$WORK/broken.isetup" > "$WORK/broken.log" 2>&1; then
  echo "apply should have failed on the missing template" >&2
  exit 1
fi
test ! -e "$WORK/marker" ||
  { echo "the first manifest ran before the later one was validated" >&2; exit 1; }
grep -q "$WORK/broken.isetup" "$WORK/broken.log" ||
  { echo "the failure does not name the broken manifest" >&2; exit 1; }
grep -q "missing-preflight.unit" "$WORK/broken.log" ||
  { echo "the failure does not name the missing template" >&2; exit 1; }

# --- a missing runtime input aborts before the first manifest runs ---
cat > "$WORK/runtime-first.isetup" <<EOF
[[command]]
description = "Create the marker"
argv = ["/usr/bin/touch", "$WORK/runtime-marker"]
EOF
cat > "$WORK/runtime-missing.isetup" <<EOF
[[file]]
source = "$WORK/does-not-exist"
dest = "$WORK/copy"
EOF
echo "--- negative: a missing runtime input ---"
if "$BIN" apply "$WORK/runtime-first.isetup" "$WORK/runtime-missing.isetup" \
  > "$WORK/runtime.log" 2>&1; then
  echo "apply should have failed on the missing file source" >&2
  exit 1
fi
test ! -e "$WORK/runtime-marker" ||
  { echo "the first manifest ran before the runtime input was checked" >&2; exit 1; }
grep -q "$WORK/does-not-exist" "$WORK/runtime.log" ||
  { echo "the failure does not name the missing input" >&2; exit 1; }

# --- a runtime input provided by an earlier manifest is accepted ---
cat > "$WORK/runtime-provider.isetup" <<EOF
[[file]]
dest = "$WORK/runtime-provided"
content = "provided by a"
EOF
cat > "$WORK/runtime-consumer.isetup" <<EOF
[[file]]
source = "$WORK/runtime-provided"
dest = "$WORK/runtime-copied"
EOF
echo "--- a source provided by the first manifest ---"
"$BIN" apply "$WORK/runtime-provider.isetup" "$WORK/runtime-consumer.isetup"
[ "$(cat "$WORK/runtime-copied")" = "provided by a" ]

# --- a later manifest targets the account the first one creates ---
cat > "$WORK/users.isetup" <<EOF
[[users.user-system]]
name = "$TARGET"

[[users.user-uid]]
name = "$TARGET"
uid = $TARGET_UID

[[users.user-chown]]
name = "$TARGET"
home = "$TARGET_HOME"

[[users.user-subuid]]
name = "$TARGET"

[[users.user-subgid]]
name = "$TARGET"

[[users.user-linger]]
name = "$TARGET"
EOF

cat > "$WORK/apps.isetup" <<EOF
target_user = "$TARGET"

[[quadlet]]
name = "$APP"
template = "app.unit"
image = "docker.io/library/alpine@sha256:0123456789abcdef"
EOF

echo "--- apply: a real target created by the first manifest ---"
sudo "$BIN" apply "$WORK/users.isetup" "$WORK/apps.isetup" | tee "$WORK/apply.log"
sudo test -f "$UNIT" ||
  { echo "the target's container unit was not written" >&2; exit 1; }

echo "E2E_PREFLIGHT_OK"
