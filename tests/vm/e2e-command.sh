#!/usr/bin/env bash
# e2e-command.sh — end-to-end test of the command module, executed INSIDE the VM
# (not on the host). Applies explicit-argv commands with the two guards, sudo, a
# spaced argument, then asserts idempotence (the creates guard skips a re-run)
# and that an invalid entry fails check and a non-zero command fails the apply.
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-command
BIN="$HOME/infinity-setup"

rm -rf "$WORK"
mkdir -p "$WORK"
touch "$WORK/guard"

cat > "$WORK/command-test.isetup" <<EOF
[[command]]
description = "Create the marker"
argv = ["/usr/bin/touch", "$WORK/marker"]
creates = "$WORK/marker"

[[command]]
description = "Skip when the guard succeeds"
argv = ["/usr/bin/touch", "$WORK/skipped"]
unless = ["/usr/bin/test", "-f", "$WORK/guard"]

[[command]]
description = "Keep a spaced argument whole"
argv = ["/usr/bin/printf", "%s\n", "hello world"]

[[command]]
description = "Report the effective uid"
argv = ["/usr/bin/id", "-u"]
sudo = true
EOF

cd "$HOME"
echo "--- check ---"
"$BIN" check "$WORK/command-test.isetup"
echo "--- plan ---"
PLAN="$("$BIN" plan "$WORK/command-test.isetup")"
echo "$PLAN"
grep -qF 'Create the marker' <<<"$PLAN" ||
  { echo "the plan does not show the command description" >&2; exit 1; }
grep -qF '$ /usr/bin/touch' <<<"$PLAN" ||
  { echo "the plan does not show the argv" >&2; exit 1; }
grep -qF '"hello world"' <<<"$PLAN" ||
  { echo "the plan does not quote an ambiguous argument" >&2; exit 1; }

echo "--- apply ---"
"$BIN" apply "$WORK/command-test.isetup" | tee "$WORK/apply.log"
test -f "$WORK/marker"
test ! -e "$WORK/skipped"
grep -q 'hello world' "$WORK/apply.log" ||
  { echo "the spaced argument was split" >&2; exit 1; }
grep -qx '0' "$WORK/apply.log" ||
  { echo "the sudo command did not run as root" >&2; exit 1; }

# The creates guard skips the marker command on a re-run.
echo "--- apply again: the creates guard skips ---"
"$BIN" apply "$WORK/command-test.isetup" | tee "$WORK/apply2.log"
grep -q 'skipped: .*marker exists' "$WORK/apply2.log" ||
  { echo "the creates guard did not skip the command" >&2; exit 1; }

# Negative: an empty argv must fail check, before anything runs.
cat > "$WORK/empty-argv.isetup" <<'EOF'
[[command]]
description = "No argv"
argv = []
EOF
if "$BIN" check "$WORK/empty-argv.isetup" > "$WORK/empty.log" 2>&1; then
  echo "check should have failed on an empty argv" >&2
  exit 1
fi
grep -q 'argv' "$WORK/empty.log" ||
  { echo "the error does not mention argv" >&2; exit 1; }

# Negative: a non-zero command fails the apply and names the argv.
cat > "$WORK/fail.isetup" <<'EOF'
[[command]]
description = "Fail on purpose"
argv = ["/usr/bin/false"]
EOF
if "$BIN" apply "$WORK/fail.isetup" > "$WORK/fail.log" 2>&1; then
  echo "apply should have failed on a non-zero command" >&2
  exit 1
fi
grep -q '/usr/bin/false' "$WORK/fail.log" ||
  { echo "the failure does not name the argv" >&2; exit 1; }
grep -q 'exit code 1' "$WORK/fail.log" ||
  { echo "the failure does not report the exit code" >&2; exit 1; }

echo "E2E_COMMAND_OK"
