#!/usr/bin/env bash
# e2e-git.sh — end-to-end test of the git module, executed INSIDE the VM (not
# on the host). Builds a local source repository, clones it with and without a
# ref, re-applies to check the convergence, fast-forwards after a new commit,
# checks out a tag and a commit detached, and asserts that a destination that
# is not a repository fails the apply.
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-git
BIN="$HOME/infinity-setup"
SRC="$WORK/src/repo"

sudo rm -rf "$WORK"
mkdir -p "$WORK/src"

if ! command -v git >/dev/null 2>&1; then
  sudo dnf install -y git >/dev/null
fi

git init -q "$SRC"
git -C "$SRC" config user.email e2e@example.com
git -C "$SRC" config user.name e2e
echo one > "$SRC/file.txt"
git -C "$SRC" add file.txt
git -C "$SRC" commit -qm "one"
git -C "$SRC" tag v1

# --- clone, no ref: the default branch is checked out ---
cat > "$WORK/clone.isetup" <<EOF
[[git]]
repo = "$SRC"
dest = "$WORK/checkout"
EOF

cd "$HOME"
echo "--- check does not clone ---"
"$BIN" check "$WORK/clone.isetup"
test ! -e "$WORK/checkout"

echo "--- plan ---"
PLAN="$("$BIN" plan "$WORK/clone.isetup")"
echo "$PLAN"
grep -qF "Clone $SRC into $WORK/checkout" <<<"$PLAN" ||
  { echo "the plan does not show the clone" >&2; exit 1; }
grep -qF "\$ git clone -- $SRC $WORK/checkout" <<<"$PLAN" ||
  { echo "the plan does not show the clone argv" >&2; exit 1; }
test ! -e "$WORK/checkout"

echo "--- apply ---"
"$BIN" apply "$WORK/clone.isetup" | tee "$WORK/apply.log"
[ "$(cat "$WORK/checkout/file.txt")" = "one" ]
branch="$(git -C "$WORK/checkout" rev-parse --abbrev-ref HEAD)"
[ "$branch" != "HEAD" ] || { echo "without a ref the checkout must stay on a branch" >&2; exit 1; }

# --- re-apply: no clone, the pull is a no-op ---
echo "--- re-apply: converged ---"
"$BIN" apply "$WORK/clone.isetup" | tee "$WORK/apply2.log"
grep -q 'skipped: guard is satisfied' "$WORK/apply2.log" ||
  { echo "the clone guard did not skip an existing repository" >&2; exit 1; }
[ "$(cat "$WORK/checkout/file.txt")" = "one" ]

# --- a new source commit is fast-forwarded ---
echo two >> "$SRC/file.txt"
git -C "$SRC" commit -qam "two"
echo "--- apply: fast-forward ---"
"$BIN" apply "$WORK/clone.isetup" | tee "$WORK/apply3.log"
[ "$(sed -n '2p' "$WORK/checkout/file.txt")" = "two" ]

# --- ref on a tag: detached at the tagged commit (before the second commit) ---
cat > "$WORK/tag.isetup" <<EOF
[[git]]
repo = "$SRC"
dest = "$WORK/tagged"
ref = "v1"
EOF
echo "--- apply: tag ref ---"
"$BIN" apply "$WORK/tag.isetup"
[ "$(cat "$WORK/tagged/file.txt")" = "one" ]
[ "$(git -C "$WORK/tagged" rev-parse --abbrev-ref HEAD)" = "HEAD" ]
echo "--- re-apply: tag ref is idempotent ---"
"$BIN" apply "$WORK/tag.isetup"
[ "$(cat "$WORK/tagged/file.txt")" = "one" ]

# --- ref on a commit: detached at HEAD ---
SHA="$(git -C "$SRC" rev-parse HEAD)"
cat > "$WORK/sha.isetup" <<EOF
[[git]]
repo = "$SRC"
dest = "$WORK/sha"
ref = "$SHA"
EOF
echo "--- apply: commit ref ---"
"$BIN" apply "$WORK/sha.isetup"
[ "$(sed -n '2p' "$WORK/sha/file.txt")" = "two" ]
[ "$(git -C "$WORK/sha" rev-parse HEAD)" = "$SHA" ]

# --- negative: a destination that exists but is not a repository ---
mkdir -p "$WORK/not-a-repo"
echo x > "$WORK/not-a-repo/file"
cat > "$WORK/not-a-repo.isetup" <<EOF
[[git]]
repo = "$SRC"
dest = "$WORK/not-a-repo"
EOF
echo "--- negative: a non-repository destination fails ---"
if "$BIN" apply "$WORK/not-a-repo.isetup" > "$WORK/not-a-repo.log" 2>&1; then
  echo "apply should have failed on a non-repository destination" >&2
  exit 1
fi
grep -q "$WORK/not-a-repo" "$WORK/not-a-repo.log" ||
  { echo "the failure does not name the destination" >&2; exit 1; }

sudo rm -rf "$WORK"
echo "E2E_GIT_OK"
