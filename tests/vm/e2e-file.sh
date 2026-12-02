#!/usr/bin/env bash
# e2e-file.sh — end-to-end test of the file module, executed INSIDE the VM
# (not on the host). Applies a generated .isetup manifest exercising every op
# (write, mkdir, copy, move, symlink) plus mode (chmod) and owner (chown,
# sudo), and asserts the resulting filesystem state. The write case uses a
# content entry holding literal JSON braces plus an @{variable.*} reference.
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
# A path with a space must reach cp as one argument (ADR-0013).
echo "space-payload" > "$WORK/src/payload space.txt"

# Manifest: refs resolved at parse time (@{variable.*}); the copy entry also
# carries a mode, the move entry an owner, so both yield a second step. The
# first entry writes inline content: literal JSON braces must survive, the
# @{variable.work} ref inside must resolve, and mode applies after the write.
cat > "$WORK/file-test.isetup" <<EOF
[variable]
work = "$WORK"
user = "$USER"

[[file]]
dest = "@{variable.work}/out/config.json"
content = "{\"name\": \"e2e-file\", \"dir\": \"@{variable.work}\", \"nested\": {\"enabled\": true}}"
mode = "600"

[[file]]
source = "@{variable.work}/src/payload.txt"
dest = "@{variable.work}/out/copied.txt"
mode = "640"

[[file]]
source = "@{variable.work}/src/payload space.txt"
dest = "@{variable.work}/out/copied space.txt"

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
# Write case: the file exists, its literal JSON braces are intact, the
# @{variable.work} reference was resolved, and mode 600 was applied after.
test -f "$WORK/out/config.json"
EXPECTED='{"name": "e2e-file", "dir": "'"$WORK"'", "nested": {"enabled": true}}'
grep -qF "$EXPECTED" "$WORK/out/config.json"
[ "$(stat -c %a "$WORK/out/config.json")" = "600" ]
test -f "$WORK/out/copied.txt"
cmp "$WORK/src/payload.txt" "$WORK/out/copied.txt"
[ "$(stat -c %a "$WORK/out/copied.txt")" = "640" ]
# The path with a space was copied as one argument (ADR-0013).
test -f "$WORK/out/copied space.txt"
cmp "$WORK/src/payload space.txt" "$WORK/out/copied space.txt"
test -f "$WORK/out/moved.txt"
test ! -e "$WORK/src/movable.txt"
[ "$(stat -c %U "$WORK/out/moved.txt")" = "$USER" ]
test -L "$WORK/link.txt"
[ "$(readlink "$WORK/link.txt")" = "$WORK/out/copied.txt" ]

# A content-only manifest applied twice: the second write is unchanged.
cat > "$WORK/write-test.isetup" <<EOF
[[file]]
dest = "$WORK/out/written.txt"
content = "stable content"
EOF
"$BIN" apply "$WORK/write-test.isetup"
"$BIN" apply "$WORK/write-test.isetup" | tee "$WORK/write-second.log"
grep -q 'Write file content (unchanged' "$WORK/write-second.log" ||
  { echo "the second write was not reported as unchanged" >&2; exit 1; }
test -f "$WORK/out/written.txt"

# Managed block: appended, then replaced, the surrounding lines preserved.
printf '127.0.0.1 localhost\n' > "$WORK/out/block.txt"
cat > "$WORK/block-test.isetup" <<EOF
[[file]]
dest = "$WORK/out/block.txt"
managed_block = "apps"
content = "10.0.0.5 traefik"
EOF
"$BIN" apply "$WORK/block-test.isetup"
grep -q '127.0.0.1 localhost' "$WORK/out/block.txt"
grep -q '# BEGIN infinity-setup:apps' "$WORK/out/block.txt"
grep -q '10.0.0.5 traefik' "$WORK/out/block.txt"

cat > "$WORK/block-test.isetup" <<EOF
[[file]]
dest = "$WORK/out/block.txt"
managed_block = "apps"
content = "10.0.0.6 traefik"
EOF
"$BIN" apply "$WORK/block-test.isetup"
grep -q '10.0.0.6 traefik' "$WORK/out/block.txt"
! grep -q '10.0.0.5' "$WORK/out/block.txt"
grep -q '127.0.0.1 localhost' "$WORK/out/block.txt"

# Remove a file, then remove it again (idempotent).
cat > "$WORK/remove-test.isetup" <<EOF
[[file]]
op = "remove"
dest = "$WORK/out/written.txt"
EOF
"$BIN" apply "$WORK/remove-test.isetup"
test ! -e "$WORK/out/written.txt"
"$BIN" apply "$WORK/remove-test.isetup"

# Remove a directory recursively.
mkdir -p "$WORK/out/gone/sub"
echo x > "$WORK/out/gone/sub/file"
cat > "$WORK/remove-dir-test.isetup" <<EOF
[[file]]
op = "remove-dir"
dest = "$WORK/out/gone"
EOF
"$BIN" apply "$WORK/remove-dir-test.isetup"
test ! -e "$WORK/out/gone"

# Recursive mode on an existing tree.
mkdir -p "$WORK/out/tree/sub"
echo x > "$WORK/out/tree/sub/file"
cat > "$WORK/recursive-test.isetup" <<EOF
[[file]]
op = "mkdir"
dest = "$WORK/out/tree"
mode = "700"
recursive = true
EOF
"$BIN" apply "$WORK/recursive-test.isetup"
[ "$(stat -c %a "$WORK/out/tree/sub")" = "700" ]
[ "$(stat -c %a "$WORK/out/tree/sub/file")" = "700" ]
echo "E2E_FILE_OK"
