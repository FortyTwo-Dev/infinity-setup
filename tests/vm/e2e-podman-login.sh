#!/usr/bin/env bash
# e2e-podman-login.sh — a rootless target logs in to a TLS registry whose CA is
# provided by the manifest. Generates a CA/leaf with the TLS module, starts a
# local registry over TLS, installs the CA in the target's certs.d through
# [[podman.login]] cacert, and checks the login.
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-podman-login
DIR=/etc/isetup-e2e-podman-login
BIN="$HOME/infinity-setup"
TARGET=logintarget
TARGET_UID=4755
TARGET_HOME="/home/$TARGET"
REGISTRY=localhost:5005
PASSWORD_FILE=/root/isetup-e2e-login.pass
PASSWORD=s3cr3t-e2e-login
CA="$DIR/login-root.crt"
REGISTRY_IMAGE=docker.io/library/registry:2

source "$(dirname "$0")/lib.sh"
ensure_cmd podman
ensure_cmd curl
ensure_cmd openssl

cleanup() {
  sudo podman rm -f e2e-login-registry >/dev/null 2>&1 || true
  sudo loginctl disable-linger "$TARGET" >/dev/null 2>&1 || true
  sudo systemctl stop "user@$TARGET_UID.service" >/dev/null 2>&1 || true
  sudo pkill -u "$TARGET" >/dev/null 2>&1 || true
  sudo userdel -r "$TARGET" >/dev/null 2>&1 || true
  sudo rm -rf "$DIR"
  sudo rm -f "$PASSWORD_FILE"
  rm -rf "$WORK"
}
trap cleanup EXIT

cleanup
mkdir -p "$WORK"

cat > "$WORK/users.isetup" <<EOF
[[users.user-system]]
name = "$TARGET"

[[users.user-uid]]
name = "$TARGET"
uid = $TARGET_UID

[[users.user-subuid]]
name = "$TARGET"

[[users.user-subgid]]
name = "$TARGET"

[[users.user-linger]]
name = "$TARGET"
EOF

cat > "$WORK/tls.isetup" <<EOF
[[tls]]
kind = "root"
name = "login-root"
dir = "$DIR"
days = 3650

[[tls]]
kind = "leaf"
name = "registry"
dir = "$DIR"
ca = "login-root"
common_name = "localhost"
san = ["DNS:localhost", "IP:127.0.0.1"]
days = 40
renew_days = 30
EOF

cat > "$WORK/login.isetup" <<EOF
target_user = "$TARGET"

[[podman.login]]
registry = "$REGISTRY"
username = "e2e"
password_file = "$PASSWORD_FILE"
cacert = "$CA"
EOF

printf '%s' "$PASSWORD" | sudo tee "$PASSWORD_FILE" >/dev/null
sudo chmod 600 "$PASSWORD_FILE"

cd "$HOME"
sudo "$BIN" apply "$WORK/users.isetup" >/dev/null
sudo "$BIN" apply "$WORK/tls.isetup" >/dev/null
sudo systemctl start "user@$TARGET_UID.service" >/dev/null 2>&1 || true

echo "--- start a TLS registry ---"
sudo podman pull -q "$REGISTRY_IMAGE" >/dev/null
sudo podman run -d --name e2e-login-registry -p 5005:5000 \
  -v "$DIR/registry.crt:/certs/domain.crt:ro" \
  -v "$DIR/registry.key:/certs/domain.key:ro" \
  -e REGISTRY_HTTP_ADDR=0.0.0.0:5000 \
  -e REGISTRY_HTTP_TLS_CERTIFICATE=/certs/domain.crt \
  -e REGISTRY_HTTP_TLS_KEY=/certs/domain.key \
  "$REGISTRY_IMAGE" >/dev/null
for _ in $(seq 1 50); do
  curl --silent --fail --cacert "$CA" "https://$REGISTRY/v2/" >/dev/null 2>&1 && break
  sleep 0.2
done
curl --silent --fail --cacert "$CA" "https://$REGISTRY/v2/" >/dev/null ||
  { echo "the TLS registry did not start" >&2; exit 1; }

echo "--- login with the manifest CA ---"
sudo "$BIN" apply "$WORK/login.isetup" | tee "$WORK/apply.log"
grep -q "$PASSWORD" "$WORK/apply.log" && { echo "the password leaked" >&2; exit 1; }

CA_FILE="$TARGET_HOME/.config/containers/certs.d/$REGISTRY/ca.crt"
AUTH_FILE="$TARGET_HOME/.config/containers/auth.json"
[ "$(sudo stat -c %U "$CA_FILE")" = "$TARGET" ]
[ "$(sudo stat -c %a "$CA_FILE")" = "644" ]
sudo test -f "$AUTH_FILE"
[ "$(sudo stat -c %U "$AUTH_FILE")" = "$TARGET" ]

TARGET_ENV=(
  runuser -u "$TARGET" --
  env -C "$TARGET_HOME"
  "XDG_RUNTIME_DIR=/run/user/$TARGET_UID"
  "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$TARGET_UID/bus"
  "HOME=$TARGET_HOME"
  "REGISTRY_AUTH_FILE=$TARGET_HOME/.config/containers/auth.json"
)
[ "$(sudo "${TARGET_ENV[@]}" podman login --get-login "$REGISTRY")" = "e2e" ]

echo "--- re-apply: the login guard skips ---"
sudo "$BIN" apply "$WORK/login.isetup" | tee "$WORK/apply2.log"
grep -q 'skipped: guard is satisfied' "$WORK/apply2.log" ||
  { echo "the login guard did not skip" >&2; exit 1; }

# A different user in the auth file must not satisfy the guard: the login has
# to run again for the requested username.
echo "--- a different logged-in user is replaced ---"
printf 'x' | sudo "${TARGET_ENV[@]}" podman login --username other \
  --password-stdin "$REGISTRY" >/dev/null
[ "$(sudo "${TARGET_ENV[@]}" podman login --get-login "$REGISTRY")" = "other" ]
sudo "$BIN" apply "$WORK/login.isetup" | tee "$WORK/apply3.log"
[ "$(sudo "${TARGET_ENV[@]}" podman login --get-login "$REGISTRY")" = "e2e" ]

echo "E2E_PODMAN_LOGIN_OK"
