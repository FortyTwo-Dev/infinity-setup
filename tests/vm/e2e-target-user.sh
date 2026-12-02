#!/usr/bin/env bash
# e2e-target-user.sh — end-to-end test of the `target_user` feature, executed
# INSIDE the VM (not on the host). Creates a dedicated system account with a
# pinned uid, its home, subordinate IDs and lingering, then applies a bootstrap
# manifest and an apps manifest in one command. The apps manifest names
# `target_user = "<TARGET>"`; its quadlet unit lands in the root-owned per-uid
# path and its socket in /etc/systemd/user, and the socket is active in the
# target's manager and listens on 18081. A negative case runs the apps apply
# without root, with a config that names no target, and expects a
# `target_user`/`root` error.
#
# Must run as the cloud user (the negative case depends on being unprivileged);
# privilege is taken only through passwordless sudo.
#
# Expects: ~/infinity-setup (binary) and ~/templates/ already copied by
# `vm-test.sh up`.

set -euo pipefail

if [[ "$EUID" -eq 0 ]]; then
  echo "run this script as the cloud user, not as root" >&2
  exit 1
fi

WORK=/tmp/isetup-e2e-target-user
BIN="$HOME/infinity-setup"

# Names that cannot collide with distribution accounts or shipped units.
TARGET=isetuptarget
TARGET_UID=4711
TARGET_HOME="/home/$TARGET"
APP=isetuptargetapp
PORT=18081
TEMPLATE="$APP.unit"

CONF="$WORK/target-user.toml"
USERS_MANIFEST="$WORK/users.isetup"
APPS_MANIFEST="$WORK/apps.isetup"
TEMPLATE_PATH="$HOME/templates/quadlet/$TEMPLATE"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

# Idempotent teardown: stop the unit in the target's manager, drop lingering
# and the sessions, delete the account, its private group, its subordinate ID
# ranges and anything left of its home, then the fixtures.
cleanup() {
  set +e
  local uid
  uid="$(id -u "$TARGET" 2>/dev/null)"
  if [[ -n "$uid" ]]; then
    sudo runuser -u "$TARGET" -- env "XDG_RUNTIME_DIR=/run/user/$uid" \
      systemctl --user stop "$APP.socket" >/dev/null 2>&1
    sudo runuser -u "$TARGET" -- env "XDG_RUNTIME_DIR=/run/user/$uid" \
      systemctl --user disable "$APP.socket" >/dev/null 2>&1
    sudo runuser -u "$TARGET" -- env "XDG_RUNTIME_DIR=/run/user/$uid" \
      systemctl --user daemon-reload >/dev/null 2>&1
    sudo loginctl disable-linger "$TARGET" >/dev/null 2>&1
    sudo loginctl terminate-user "$TARGET" >/dev/null 2>&1
    sudo pkill -u "$TARGET" >/dev/null 2>&1
    sleep 1
  fi
  if getent passwd "$TARGET" >/dev/null 2>&1; then
    sudo userdel -r "$TARGET" >/dev/null 2>&1
  fi
  if getent group "$TARGET" >/dev/null 2>&1; then
    sudo groupdel "$TARGET" >/dev/null 2>&1
  fi
  if [[ -e /etc/subuid || -e /etc/subgid ]]; then
    sudo sed -i "/^${TARGET}:/d" /etc/subuid /etc/subgid >/dev/null 2>&1
  fi
  # userdel -r may leave the home behind (busy mount, partial removal).
  if [[ -d "$TARGET_HOME" ]]; then
    case "$TARGET_HOME" in
      "/home/$TARGET") sudo rm -rf "$TARGET_HOME" ;;
    esac
  fi
  # The target units live in root-owned system paths, not in the home.
  sudo rm -f "/etc/systemd/user/$APP.socket"
  sudo rm -f "/etc/containers/systemd/users/$TARGET_UID/$APP.container"
  sudo rmdir "/etc/containers/systemd/users/$TARGET_UID" >/dev/null 2>&1
  rm -f "$TEMPLATE_PATH"
  rm -rf "$WORK"
  return 0
}

( cleanup )
trap cleanup EXIT

mkdir -p "$WORK" "$HOME/templates/quadlet"
cd "$HOME"

# The quadlet generator ships with podman; minimal cloud images (Debian) do not
# provide it, and the socket unit needs the generated service to exist.
if ! command -v podman >/dev/null 2>&1; then
  if command -v dnf >/dev/null 2>&1; then
    sudo dnf install -y podman >/dev/null
  else
    sudo apt-get update -qq
    sudo apt-get install -y podman >/dev/null
  fi
fi

cat > "$USERS_MANIFEST" <<EOF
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

# The machine default names another account on purpose: the apps manifest's
# own target_user must win, which the per-uid container path below proves.
cat > "$CONF" <<EOF
target_user = "root"
EOF

# The user-side quadlet template: one socket unit and one container unit, both
# written under root-owned system paths read by the target's rootless manager.
cat > "$TEMPLATE_PATH" <<'EOF'
# @verb: socket
# @dest: @{systemd_dir}/@{name}.socket
# @description: @{name} socket unit
[Unit]
Description=@{name} socket activation
[Socket]
@{listen_lines}
[Install]
WantedBy=sockets.target

# @verb: container
# @dest: @{quadlet_dir}/@{name}.container
# @description: @{name} container unit
[Unit]
Description=@{name}
[Container]
Image=@{image}
ContainerName=@{name}
NoNewPrivileges=true
DropCapability=ALL
[Service]
Restart=always
EOF

cat > "$APPS_MANIFEST" <<EOF
target_user = "$TARGET"

[[quadlet]]
name = "$APP"
template = "$TEMPLATE"
image = "docker.io/library/alpine@sha256:0123456789abcdef"
socket = ["$PORT"]

[systemd]
reload = true
start = ["$APP.socket"]
EOF

# One command, two manifests, processed in order: the first creates the
# account, the second targets it. The 077 umask must not leak to the units.
echo "--- apply bootstrap and apps in one run (root, umask 077) ---"
sudo sh -c 'umask 077; exec "$0" --config "$1" apply "$2" "$3"' \
  "$BIN" "$CONF" "$USERS_MANIFEST" "$APPS_MANIFEST"

# The account exists with the pinned uid and the expected home, owns it, has
# subordinate ranges and lingering.
getent passwd "$TARGET" >/dev/null || fail "account $TARGET does not exist"
actual_home="$(getent passwd "$TARGET" | cut -d: -f6)"
[[ "$actual_home" == "$TARGET_HOME" ]] ||
  fail "home is $actual_home, expected $TARGET_HOME"
[[ "$(id -u "$TARGET")" == "$TARGET_UID" ]] ||
  fail "uid is $(id -u "$TARGET"), expected $TARGET_UID"
[[ "$(stat -c %U "$TARGET_HOME")" == "$TARGET" ]] ||
  fail "$TARGET_HOME is owned by $(stat -c %U "$TARGET_HOME"), expected $TARGET"
grep -q "^${TARGET}:" /etc/subuid || fail "no subordinate UID range for $TARGET"
grep -q "^${TARGET}:" /etc/subgid || fail "no subordinate GID range for $TARGET"
[[ "$(loginctl show-user "$TARGET" -p Linger)" == "Linger=yes" ]] ||
  fail "lingering is not enabled for $TARGET"

# check and plan must work without root, once the account exists.
echo "--- check (unprivileged) ---"
"$BIN" --config "$CONF" check "$APPS_MANIFEST"
echo "--- plan (unprivileged) ---"
"$BIN" --config "$CONF" plan "$APPS_MANIFEST"

SOCK="/etc/systemd/user/$APP.socket"
CONT="/etc/containers/systemd/users/$TARGET_UID/$APP.container"

sudo test -f "$SOCK" || fail "$SOCK was not written"
sudo test -f "$CONT" || fail "$CONT was not written"
[[ "$(sudo stat -c %U "$SOCK")" == "root" ]] ||
  fail "$SOCK is owned by $(sudo stat -c %U "$SOCK"), expected root"
[[ "$(sudo stat -c %U "$CONT")" == "root" ]] ||
  fail "$CONT is owned by $(sudo stat -c %U "$CONT"), expected root"

# The 077 umask of the apply must not leak to the root-owned units and their
# directory: the account's manager has to read them (ADR-0014).
[[ "$(sudo stat -c %a "$SOCK")" == "644" ]] ||
  fail "$SOCK is $(sudo stat -c %a "$SOCK"), expected 0644"
[[ "$(sudo stat -c %a "$CONT")" == "644" ]] ||
  fail "$CONT is $(sudo stat -c %a "$CONT"), expected 0644"
[[ "$(sudo stat -c %a "/etc/containers/systemd/users/$TARGET_UID")" == "755" ]] ||
  fail "the per-uid directory is not 0755"

# The parent directories are root-owned and not group/world-writable: that is
# what stops the account from replacing a unit with a symlink.
for dir in /etc/systemd/user "/etc/containers/systemd/users/$TARGET_UID"; do
  [[ "$(sudo stat -c %U "$dir")" == "root" ]] ||
    fail "$dir is owned by $(sudo stat -c %U "$dir"), expected root"
  perms="$(sudo stat -c %a "$dir")"
  case "${perms: -1}" in
    2 | 3 | 6 | 7) fail "$dir is group/world-writable ($perms)" ;;
  esac
done

# The per-uid quadlet file is the source of the generated service: this is the
# claim the written paths alone do not prove.
source_path="$(sudo runuser -u "$TARGET" -- env "XDG_RUNTIME_DIR=/run/user/$TARGET_UID" \
  systemctl --user show -p SourcePath "$APP.service" | cut -d= -f2-)"
[[ "$source_path" == "$CONT" ]] ||
  fail "$APP.service SourcePath is '$source_path', expected $CONT"

state="$(sudo runuser -u "$TARGET" -- env "XDG_RUNTIME_DIR=/run/user/$TARGET_UID" \
  systemctl --user is-active "$APP.socket")"
[[ "$state" == "active" ]] ||
  fail "$APP.socket is '$state' in $TARGET's manager, expected active"

ss -ltnH | awk '{print $4}' | grep -qE ":${PORT}$" ||
  fail "nothing listens on $PORT in $TARGET's manager"

# Negative: a config without target_user must still refuse on the manifest's
# own target, before doing anything, naming both `target_user` and root.
echo "--- negative: apply without root ---"
NO_TARGET_CONF="$WORK/no-target.toml"
: > "$NO_TARGET_CONF"
set +e
out="$("$BIN" --config "$NO_TARGET_CONF" apply "$APPS_MANIFEST" 2>&1)"
rc=$?
set -e
[[ "$rc" -ne 0 ]] || fail "unprivileged apply with target_user succeeded"
grep -q 'target_user' <<<"$out" ||
  fail "error does not mention target_user: $out"
grep -qi 'root' <<<"$out" ||
  fail "error does not mention root: $out"

# Negative: the preflight refuses before the first manifest is applied.
echo "--- negative: preflight across manifests ---"
cat > "$WORK/pre.isetup" <<EOF
[[file]]
dest = "$WORK/pre-written.txt"
content = "must not be written"
EOF
set +e
out="$("$BIN" --config "$NO_TARGET_CONF" apply "$WORK/pre.isetup" "$APPS_MANIFEST" 2>&1)"
rc=$?
set -e
[[ "$rc" -ne 0 ]] || fail "the multi-manifest apply should have failed without root"
test ! -e "$WORK/pre-written.txt" ||
  fail "the first manifest was applied before the root preflight"
grep -q 'target_user' <<<"$out" ||
  fail "error does not mention target_user: $out"

# Uninstall: stop and disable the unit, then the cleanup removes the files.
echo "--- uninstall: stop, disable, remove the units ---"
cat > "$WORK/uninstall.isetup" <<EOF
target_user = "$TARGET"

[systemd]
stop = ["$APP.socket"]
disable = ["$APP.socket"]

[[quadlet]]
name = "$APP"
state = "absent"
EOF
sudo "$BIN" --config "$CONF" apply "$WORK/uninstall.isetup"
sudo test ! -e "$SOCK" || fail "$SOCK still exists after cleanup"
sudo test ! -e "$CONT" || fail "$CONT still exists after cleanup"
state="$(sudo runuser -u "$TARGET" -- env "XDG_RUNTIME_DIR=/run/user/$TARGET_UID" \
  systemctl --user is-active "$APP.socket" 2>/dev/null || true)"
[[ "$state" != "active" ]] || fail "$APP.socket is still active after stop"

# The account is removed in a second manifest, after its services.
echo "--- uninstall: remove the account ---"
cat > "$WORK/remove-user.isetup" <<EOF
[[users.user-linger-disable]]
name = "$TARGET"

[[users.user-terminate]]
name = "$TARGET"

[[users.user-remove]]
name = "$TARGET"
EOF
sudo "$BIN" apply "$WORK/remove-user.isetup"
if getent passwd "$TARGET" >/dev/null; then
  fail "$TARGET still exists after user-remove"
fi

cleanup
trap - EXIT
echo "E2E_TARGET_USER_OK"
