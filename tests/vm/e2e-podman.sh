#!/usr/bin/env bash
# e2e-podman.sh — end-to-end test of the podman module, executed INSIDE the VM
# (not on the host). Creates a target account, then, in that account's session,
# creates a network, a secret read from a root-only file, builds an image and
# pulls a digest-pinned image. Re-applies to check the guards, asserts the
# storage belongs to the target (not root), and that the secret never reaches
# the plan or the logs.
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-podman
BIN="$HOME/infinity-setup"
TARGET=podmgr
TARGET_UID=4733
TARGET_HOME="/home/$TARGET"
SECRET_FILE=/root/isetup-e2e-secret
SECRET_VALUE=s3cr3t-e2e
NETWORK=e2eservices
BUILD_TAG=localhost/e2e-bind:1.0.0
ALPINE=docker.io/library/alpine:3.20
DIGEST=

source "$(dirname "$0")/lib.sh"
ensure_cmd podman

cleanup() {
  sudo loginctl disable-linger "$TARGET" >/dev/null 2>&1 || true
  sudo systemctl stop "user@$TARGET_UID.service" >/dev/null 2>&1 || true
  sudo userdel -r "$TARGET" >/dev/null 2>&1 || true
  sudo rm -f "$SECRET_FILE"
  sudo podman network rm -f "$NETWORK" >/dev/null 2>&1 || true
  sudo podman rmi -f "$BUILD_TAG" >/dev/null 2>&1 || true
  if [ -n "$DIGEST" ]; then
    sudo podman rmi -f "docker.io/library/alpine@$DIGEST" >/dev/null 2>&1 || true
  fi
  rm -rf "$WORK"
}
trap cleanup EXIT

cleanup
mkdir -p "$WORK"

# --- create the target account ---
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
sudo "$BIN" apply "$WORK/users.isetup"
sudo systemctl start "user@$TARGET_UID.service"
sleep 1

TARGET_ENV=(
  runuser -u "$TARGET" --
  env -C "$TARGET_HOME"
  "XDG_RUNTIME_DIR=/run/user/$TARGET_UID"
  "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$TARGET_UID/bus"
  "HOME=$TARGET_HOME"
  "REGISTRY_AUTH_FILE=$TARGET_HOME/.config/containers/auth.json"
)

# The digest of a real image, discovered in the target's storage, then removed
# so the module's pull really happens.
sudo "${TARGET_ENV[@]}" podman pull -q "$ALPINE" >/dev/null
DIGEST="$(sudo "${TARGET_ENV[@]}" podman image inspect --format '{{.Digest}}' "$ALPINE")"
sudo "${TARGET_ENV[@]}" podman rmi "$ALPINE" >/dev/null

# --- a build context owned by the target ---
sudo mkdir -p "$TARGET_HOME/build"
printf 'FROM scratch\nCOPY hello /hello\n' | sudo tee "$TARGET_HOME/build/Containerfile" >/dev/null
printf 'hello from the e2e build\n' | sudo tee "$TARGET_HOME/build/hello" >/dev/null
sudo chown -R "$TARGET:$TARGET" "$TARGET_HOME/build"

# A root-only secret file: the engine reads it, the target never does.
printf '%s' "$SECRET_VALUE" | sudo tee "$SECRET_FILE" >/dev/null
sudo chmod 600 "$SECRET_FILE"

cat > "$WORK/podman.isetup" <<EOF
target_user = "$TARGET"

[[podman.network]]
name = "$NETWORK"
subnet = "10.89.42.0/24"

[[podman.secret]]
name = "e2e_secret"
file = "$SECRET_FILE"

[[podman.build]]
context = "$TARGET_HOME/build"
containerfile = "Containerfile"
tag = "$BUILD_TAG"

[[podman.pull]]
image = "docker.io/library/alpine@$DIGEST"
EOF

cd "$HOME"
echo "--- check and plan do not touch the target storage ---"
"$BIN" check "$WORK/podman.isetup"
PLAN="$("$BIN" plan "$WORK/podman.isetup")"
echo "$PLAN"
if sudo "${TARGET_ENV[@]}" podman network exists "$NETWORK" 2>/dev/null; then
  echo "check/plan created the network" >&2
  exit 1
fi
if sudo "${TARGET_ENV[@]}" podman secret inspect e2e_secret >/dev/null 2>&1; then
  echo "check/plan created the secret" >&2
  exit 1
fi

echo "--- apply ---"
sudo "$BIN" apply "$WORK/podman.isetup" | tee "$WORK/apply.log"
if grep -q "$SECRET_VALUE" "$WORK/apply.log" "$WORK/podman.isetup" 2>/dev/null; then
  echo "the secret value leaked into the plan or the log" >&2
  exit 1
fi
grep -q "stdin $SECRET_FILE" <<<"$PLAN" ||
  { echo "the plan does not show the stdin file" >&2; exit 1; }

# Everything lives in the target's rootless storage.
sudo "${TARGET_ENV[@]}" podman network exists "$NETWORK"
sudo "${TARGET_ENV[@]}" podman secret inspect e2e_secret >/dev/null
sudo "${TARGET_ENV[@]}" podman image exists "$BUILD_TAG"
sudo "${TARGET_ENV[@]}" podman image exists "docker.io/library/alpine@$DIGEST"
[ "$(sudo "${TARGET_ENV[@]}" podman image inspect --format '{{.Digest}}' "docker.io/library/alpine@$DIGEST")" = "$DIGEST" ]

# Root's storage is separate: the network was not created there.
if sudo podman network exists "$NETWORK" >/dev/null 2>&1; then
  echo "the network was created in root's storage instead of the target's" >&2
  exit 1
fi

echo "--- re-apply: the guards skip the operations ---"
sudo "$BIN" apply "$WORK/podman.isetup" | tee "$WORK/apply2.log"
grep -q 'skipped: guard is satisfied' "$WORK/apply2.log" ||
  { echo "the podman guards did not skip a converged run" >&2; exit 1; }

echo "E2E_PODMAN_OK"
