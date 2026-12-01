#!/usr/bin/env bash
# e2e-users.sh — end-to-end test of the users module, executed INSIDE the VM
# (not on the host). Creates a group and a login, pins the uid, sets a
# supplementary group, a shell, subordinate IDs (defaults) and lingering,
# asserts the resulting system state, re-applies the same manifest to prove
# idempotency, checks a strict contract failure, then removes the login and
# the group.
#
# Expects: ~/infinity-setup (binary) and ~/templates/ (module contracts)
# already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-users
BIN="$HOME/infinity-setup"

# Names picked to avoid clashing with distribution accounts.
GROUP_NAME=e2eusersgrp
USER_NAME=e2eusersusr
USER_UID=42420
USER_SHELL=/bin/sh
USER_HOME="/home/$USER_NAME"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

# Best-effort removal, safe to call when the account is already absent.
remove_user_and_group() {
  if id -u "$USER_NAME" >/dev/null 2>&1; then
    sudo loginctl disable-linger "$USER_NAME" >/dev/null 2>&1 || true
    sudo userdel -r "$USER_NAME" >/dev/null 2>&1 || true
  fi
  if getent group "$GROUP_NAME" >/dev/null 2>&1; then
    sudo groupdel "$GROUP_NAME" >/dev/null 2>&1 || true
  fi
}

cleanup() {
  local rc=$?
  set +e
  remove_user_and_group
  exit "$rc"
}
trap cleanup EXIT

rm -rf "$WORK"
mkdir -p "$WORK"

# A previous run may have left the account behind.
remove_user_and_group

cat > "$WORK/users-test.isetup" <<EOF
[users]

[[users.group]]
name = "$GROUP_NAME"

[[users.user]]
name = "$USER_NAME"

[[users.user-uid]]
name = "$USER_NAME"
uid = "$USER_UID"

[[users.user-chown]]
name = "$USER_NAME"
home = "$USER_HOME"

[[users.user-shell]]
name = "$USER_NAME"
shell = "$USER_SHELL"

[[users.user-groups]]
name = "$USER_NAME"
groups = "$GROUP_NAME"

[[users.user-lock]]
name = "$USER_NAME"

# start/end omitted on purpose: the contract defaults (100000-165535) apply.
[[users.user-subuid]]
name = "$USER_NAME"

[[users.user-subgid]]
name = "$USER_NAME"

[[users.user-linger]]
name = "$USER_NAME"
EOF

cd "$HOME"
echo "--- check ---"
"$BIN" check "$WORK/users-test.isetup"
echo "--- plan ---"
"$BIN" plan "$WORK/users-test.isetup"
echo "--- apply ---"
"$BIN" apply "$WORK/users-test.isetup"

# Assertions: the group exists, the login exists with the declared uid and shell.
getent group "$GROUP_NAME" >/dev/null || fail "getent group did not find $GROUP_NAME"
PASSWD_LINE=$(getent passwd "$USER_NAME") || fail "getent passwd did not find $USER_NAME"
ACTUAL_UID=$(printf '%s\n' "$PASSWD_LINE" | cut -d: -f3)
[ "$ACTUAL_UID" = "$USER_UID" ] || fail "uid is $ACTUAL_UID, expected $USER_UID"
ACTUAL_SHELL=$(printf '%s\n' "$PASSWD_LINE" | cut -d: -f7)
[ "$ACTUAL_SHELL" = "$USER_SHELL" ] || fail "shell is $ACTUAL_SHELL, expected $USER_SHELL"

# The password is locked (a fresh login is created locked; user-lock converges
# an account that already existed).
PASSWD_STATUS=$(sudo passwd -S "$USER_NAME" | cut -d' ' -f2)
case "$PASSWD_STATUS" in
  L | LK) ;;
  *) fail "password status is $PASSWD_STATUS, expected L or LK" ;;
esac

# The supplementary group is attached.
id -nG "$USER_NAME" | tr ' ' '\n' | grep -qx "$GROUP_NAME" \
  || fail "$USER_NAME is not a member of $GROUP_NAME"

# Subordinate IDs: the default range was added, so the name is present in both
# files. Read the files directly (no NSS module exists for them).
sudo grep -q "^$USER_NAME:" /etc/subuid \
  || fail "/etc/subuid has no line for $USER_NAME"
sudo grep -q "^$USER_NAME:" /etc/subgid \
  || fail "/etc/subgid has no line for $USER_NAME"

# Lingering is enabled for the login.
[ "$(sudo loginctl show-user "$USER_NAME" --property=Linger --value)" = "yes" ] \
  || fail "lingering is not enabled for $USER_NAME"

# user-chown restored the home ownership after the uid change.
[ -d "$USER_HOME" ] || fail "home directory $USER_HOME does not exist"
[ "$(stat -c %u "$USER_HOME")" = "$USER_UID" ] \
  || fail "$USER_HOME is owned by uid $(stat -c %u "$USER_HOME"), expected $USER_UID"

# Idempotency: the same manifest applied twice still succeeds. groupadd and
# useradd return 9 on an existing entry (treated as success), and the
# subordinate-ID step is guarded by `grep ||`, so nothing fails here.
echo "--- apply (second run) ---"
"$BIN" apply "$WORK/users-test.isetup"

# Negative: a user-shell entry without `shell` must fail check, naming the
# placeholder, the verb and the template.
cat > "$WORK/users-missing-shell.isetup" <<EOF
[users]

[[users.user-shell]]
name = "$USER_NAME"
EOF

if "$BIN" check "$WORK/users-missing-shell.isetup" >"$WORK/negative.log" 2>&1; then
  fail "check should have failed on a user-shell entry without shell"
fi
grep -qF 'unknown placeholder @{shell}' "$WORK/negative.log" \
  || fail "error log does not name 'unknown placeholder @{shell}'"
grep -qF 'user-shell' "$WORK/negative.log" \
  || fail "error log does not name the user-shell verb"
grep -qF 'users.sh' "$WORK/negative.log" \
  || fail "error log does not name users.sh"

# Removal: drop the login and the group.
cat > "$WORK/users-remove.isetup" <<EOF
[users]

[[users.user-linger-disable]]
name = "$USER_NAME"

[[users.user-terminate]]
name = "$USER_NAME"

[[users.user-remove]]
name = "$USER_NAME"

[[users.group-remove]]
name = "$GROUP_NAME"
EOF

echo "--- apply (remove) ---"
"$BIN" apply "$WORK/users-remove.isetup"

if getent passwd "$USER_NAME" >/dev/null 2>&1; then
  fail "getent passwd still finds $USER_NAME after user-remove"
fi
if getent group "$GROUP_NAME" >/dev/null 2>&1; then
  fail "getent group still finds $GROUP_NAME after group-remove"
fi

echo "E2E_USERS_OK"
