#!/usr/bin/env bash
# e2e-quadlet.sh — end-to-end test of the quadlet module, executed INSIDE the
# VM (not on the host). Writes a per-service template (testapp.unit) into
# ~/templates/quadlet/, applies a generated .isetup with a [[quadlet]] entry
# (socket activation on 8080 + 8443/tcp + 8443/udp), and asserts the rendered
# unit files, daemon-reload, and the listening sockets. No image is pulled:
# the socket unit starts without the container image.
#
# Expects: ~/infinity-setup (binary) and ~/templates/ already copied by
# `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-quadlet
BIN="$HOME/infinity-setup"

source "$(dirname "$0")/lib.sh"
ensure_cmd podman

rm -rf "$WORK"
mkdir -p "$WORK" "$HOME/templates/quadlet"

# Rootless user units need the user manager running without a login session.
sudo loginctl enable-linger "$USER" >/dev/null 2>&1 || true

# The user-side template: one file, two @verb blocks -> two unit files. The
# socket is a native systemd unit (quadlet does not generate .socket files);
# the container stays a quadlet file.
cat > "$HOME/templates/quadlet/testapp.unit" <<'EOF'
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
@{network_lines}
@{secret_lines}
@{environment_lines}
@{exec_line}
@{working_dir_line}
@{auto_update_line}
@{healthcheck_lines}
NoNewPrivileges=true
DropCapability=ALL
[Service]
Restart=always
[Install]
WantedBy=default.target
EOF

cat > "$WORK/quadlet-test.isetup" <<'EOF'
[[quadlet]]
name = "testapp"
template = "testapp.unit"
image = "docker.io/library/alpine@sha256:0123456789abcdef"
socket = ["8080", "8443/tcp", "8443/udp"]
network = ["services"]
secret = ["registry_password:REGISTRY_PASSWORD"]
environment = ["TZ=UTC"]
exec = "/usr/bin/sleep infinity"
auto_update = "registry"
working_dir = "/tmp"

[quadlet.healthcheck]
cmd = "test -f /tmp/healthy"
interval = "10s"
retries = 3

[systemd]
reload = true
start = ["testapp.socket"]
restart-if-changed = ["testapp.socket"]
EOF

cd "$HOME"
echo "--- check ---"
"$BIN" check "$WORK/quadlet-test.isetup"
echo "--- plan ---"
"$BIN" plan "$WORK/quadlet-test.isetup"
# Start from no unit so the first apply really writes (and restarts).
systemctl --user stop testapp.socket testapp.service >/dev/null 2>&1 || true
rm -f "$HOME/.config/systemd/user/testapp.socket" \
  "$HOME/.config/containers/systemd/testapp.container"

echo "--- apply ---"
"$BIN" apply "$WORK/quadlet-test.isetup" | tee "$WORK/apply1.log"
grep -q '^> Restart user units only when a file changed$' "$WORK/apply1.log" ||
  { echo "restart-if-changed did not run after a write" >&2; exit 1; }

echo "--- apply again: restart-if-changed is skipped ---"
"$BIN" apply "$WORK/quadlet-test.isetup" | tee "$WORK/apply2.log"
grep -q 'Restart user units only when a file changed (skipped: nothing changed)' "$WORK/apply2.log" ||
  { echo "restart-if-changed ran without a file change" >&2; exit 1; }

# The rendered unit files.
SOCK="$HOME/.config/systemd/user/testapp.socket"
CONT="$HOME/.config/containers/systemd/testapp.container"
test -f "$SOCK"
test -f "$CONT"
grep -q "ListenStream=8080" "$SOCK"
grep -q "ListenStream=8443" "$SOCK"
grep -q "ListenDatagram=8443" "$SOCK"
grep -q "WantedBy=sockets.target" "$SOCK"
grep -q "Image=docker.io/library/alpine@sha256:0123456789abcdef" "$CONT"
grep -q "ContainerName=testapp" "$CONT"
grep -q "NoNewPrivileges=true" "$CONT"
grep -q "Network=services" "$CONT"
grep -q "Secret=registry_password,type=env,target=REGISTRY_PASSWORD" "$CONT"
grep -q "Environment=TZ=UTC" "$CONT"
grep -q "Exec=/usr/bin/sleep infinity" "$CONT"
grep -q "WorkingDir=/tmp" "$CONT"
grep -q "AutoUpdate=registry" "$CONT"
grep -q "HealthCmd=test -f /tmp/healthy" "$CONT"
grep -q "HealthInterval=10s" "$CONT"
grep -q "HealthRetries=3" "$CONT"

# systemd picks the units up (quadlet generator runs on daemon-reload) and the
# socket listens on 8080 + 8443/tcp + 8443/udp.
systemctl --user daemon-reload
systemctl --user start testapp.socket
systemctl --user is-active testapp.socket
ss -ltn | grep -E ':(8080|8443)'
ss -uln | grep -E ':8443'

# Negative: check must fail on an unbound placeholder in the template.
cat > "$HOME/templates/quadlet/bad.unit" <<'EOF'
# @verb: container
# @dest: @{home}/.config/containers/systemd/@{name}.container
[Container]
Image=@{image}
Bogus=@{nonexistent_field}
EOF
cat > "$WORK/bad.isetup" <<'EOF'
[[quadlet]]
name = "bad"
template = "bad.unit"
image = "docker.io/library/alpine@sha256:0123456789abcdef"
EOF
if "$BIN" check "$WORK/bad.isetup" 2>/dev/null; then
  echo "check should have failed on the unbound placeholder" >&2
  exit 1
fi

echo "E2E_QUADLET_OK"
