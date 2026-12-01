#!/usr/bin/env bash
# e2e-file.sh — end-to-end test of the file module, executed INSIDE the VM
# (not on the host). Applies a generated .isetup manifest exercising every op
# (mkdir, copy, move, symlink) plus mode (chmod) and owner (chown, sudo), and
# asserts the resulting filesystem state.
#
# Expects: ~/infinity-setup (binary) and ~/templates/ (module contracts)
# already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-file
BIN="$HOME/infinity-setup"

rm -rf "$WORK"
mkdir -p "$WORK/src"

# Fixtures.
echo "file-module-payload" > "$WORK/src/payload.txt"
echo "to-be-moved" > "$WORK/src/movable.txt"

# Manifest: refs resolved at parse time (@{variable.*}); the copy entry also
# carries a mode, the move entry an owner, so both yield a second step.
cat > "$WORK/file-test.isetup" <<EOF
[variable]
work = "$WORK"
user = "$USER"

[[file]]
source = "@{variable.work}/src/payload.txt"
dest = "@{variable.work}/out/copied.txt"
mode = "640"

[[file]]
op = "mkdir"
dest = "@{variable.work}/out"

[[file]]
op = "move"
source = "@{variable.work}/src/movable.txt"
dest = "@{variable.work}/out/moved.txt"
owner = "@{variable.user}"

[[file]]
op = "symlink"
source = "@{variable.work}/out/copied.txt"
dest = "@{variable.work}/link.txt"
EOF

cd "$HOME"
echo "--- plan ---"
"$BIN" plan "$WORK/file-test.isetup"
echo "--- apply ---"
"$BIN" apply "$WORK/file-test.isetup"

# Assertions.
test -d "$WORK/out"
test -f "$WORK/out/copied.txt"
cmp "$WORK/src/payload.txt" "$WORK/out/copied.txt"
[ "$(stat -c %a "$WORK/out/copied.txt")" = "640" ]
test -f "$WORK/out/moved.txt"
test ! -e "$WORK/src/movable.txt"
[ "$(stat -c %U "$WORK/out/moved.txt")" = "$USER" ]
test -L "$WORK/link.txt"
[ "$(readlink "$WORK/link.txt")" = "$WORK/out/copied.txt" ]
echo "E2E_FILE_OK"
