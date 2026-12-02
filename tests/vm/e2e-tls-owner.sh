#!/usr/bin/env bash
# e2e-tls-owner.sh — the TLS leaf key must be readable by the rootless consumer
# account. Generates a root and a leaf whose key is owned by a target account,
# then reads the key as that account (the check a rootless Traefik mount needs).
#
# Expects: ~/infinity-setup and ~/templates/ already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-tls-owner
DIR=/etc/isetup-e2e-tls-owner
BIN="$HOME/infinity-setup"
TARGET=tlsowner
TARGET_UID=4744
KEY="$DIR/leaf.key"

source "$(dirname "$0")/lib.sh"
ensure_cmd openssl

cleanup() {
  sudo userdel -r "$TARGET" >/dev/null 2>&1 || true
  sudo rm -rf "$DIR"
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
EOF

cat > "$WORK/tls.isetup" <<EOF
[[tls]]
kind = "root"
name = "owner-root"
dir = "$DIR"
days = 3650

[[tls]]
kind = "leaf"
name = "leaf"
dir = "$DIR"
ca = "owner-root"
common_name = "traefik.atnasuite.internal"
san = ["DNS:traefik.atnasuite.internal"]
owner = "$TARGET:$TARGET"
EOF

cd "$HOME"
sudo "$BIN" apply "$WORK/users.isetup" >/dev/null
sudo "$BIN" apply "$WORK/tls.isetup"

[ "$(stat -c %U:%G "$KEY")" = "$TARGET:$TARGET" ] ||
  { echo "the leaf key is not owned by $TARGET" >&2; exit 1; }
[ "$(stat -c %a "$KEY")" = "600" ]
[ "$(stat -c %U:%G "$DIR/owner-root.key")" = "root:root" ]
[ "$(stat -c %a "$DIR/owner-root.key")" = "600" ]

# The account can actually read the key, which is what a rootless bind mount
# requires.
sudo runuser -u "$TARGET" -- test -r "$KEY"
sudo runuser -u "$TARGET" -- head -c 1 "$KEY" >/dev/null

echo "E2E_TLS_OWNER_OK"
