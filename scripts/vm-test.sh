#!/usr/bin/env bash
# vm-test.sh — boot a cloud VM with QEMU and test infinity-setup inside it.
#
# Usage:
#   scripts/vm-test.sh up <distro>      # download the base image if needed, boot the VM, copy the payload
#   scripts/vm-test.sh test <distro>    # detect + plan + apply inside the VM
#   scripts/vm-test.sh e2e <distro> <tests/vm/script.sh>   # run an e2e script inside the VM
#   scripts/vm-test.sh ssh <distro> [cmd...]
#   scripts/vm-test.sh down <distro>    # stop the VM
#   scripts/vm-test.sh status           # list running VMs
#
# Distros: fedora, rocky, ubuntu, debian, arch
# Base images, VM disks, seeds and keys live in vms/ (git-ignored).
# One SSH port per distro: fedora 2222, ubuntu 2223, debian 2224, arch 2225,
# rocky 2226.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VMS="$ROOT/vms"
KEY="$VMS/vm-key"

cmd="${1:-}"
distro="${2:-}"

SSH_OPTS=(-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o IdentitiesOnly=yes
  -o PreferredAuthentications=publickey -o ConnectTimeout=5 -i "$KEY")

config() {
  case "$distro" in
    fedora)
      BASE_URL="https://dl.fedoraproject.org/pub/fedora/linux/releases/45/Cloud/x86_64/images/Fedora-Cloud-Base-Generic-45-1.4.x86_64.qcow2"
      BASE_NAME="Fedora-Cloud-Base-Generic-45-1.4.x86_64.qcow2"; BASE_FMT=qcow2
      USER_NAME=fedora; PORT=2222 ;;
    rocky)
      BASE_URL="https://download.rockylinux.org/pub/rocky/10/images/x86_64/Rocky-10-GenericCloud-Base-10.3-20261112.0.x86_64.qcow2"
      BASE_NAME="Rocky-10-GenericCloud-Base-10.3-20261112.0.x86_64.qcow2"; BASE_FMT=qcow2
      USER_NAME=rocky; PORT=2226 ;;
    ubuntu)
      BASE_URL="https://cloud-images.ubuntu.com/releases/24.04/release/ubuntu-24.04-server-cloudimg-amd64.img"
      BASE_NAME="ubuntu-24.04-server-cloudimg-amd64.img"; BASE_FMT=raw
      USER_NAME=ubuntu; PORT=2223 ;;
    debian)
      BASE_URL="https://cloud.debian.org/images/cloud/trixie/latest/debian-13-genericcloud-amd64.qcow2"
      BASE_NAME="debian-13-genericcloud-amd64.qcow2"; BASE_FMT=qcow2
      USER_NAME=debian; PORT=2224 ;;
    arch)
      BASE_URL="https://geo.mirror.pkgbuild.com/images/latest/Arch-Linux-x86_64-cloudimg.qcow2"
      BASE_NAME="Arch-Linux-x86_64-cloudimg.qcow2"; BASE_FMT=qcow2
      USER_NAME=arch; PORT=2225 ;;
    *)
      echo "unknown distro: ${distro:-<none>} (expected: fedora|ubuntu|debian|arch)" >&2
      exit 2 ;;
  esac
}

ssh_vm() { ssh "${SSH_OPTS[@]}" -p "$PORT" "$USER_NAME@localhost" "$@"; }
scp_vm() { scp "${SSH_OPTS[@]}" -P "$PORT" "$@"; }

ensure_key() {
  mkdir -p "$VMS"
  [ -f "$KEY" ] || ssh-keygen -t ed25519 -f "$KEY" -N "" -C "isetup-vm" -q
}

ensure_base() {
  mkdir -p "$VMS"
  if [ ! -f "$VMS/$BASE_NAME" ]; then
    echo "downloading $BASE_NAME ..."
    curl -fsSL -o "$VMS/$BASE_NAME" "$BASE_URL"
  fi
}

ensure_disk() {
  [ -f "$VMS/$distro.qcow2" ] || \
    qemu-img create -f qcow2 -b "$VMS/$BASE_NAME" -F "$BASE_FMT" "$VMS/$distro.qcow2" 20G
}

make_seed() {
  local dir
  dir="$(mktemp -d)"
  cat > "$dir/user-data" <<EOF
#cloud-config
ssh_authorized_keys:
  - $(cat "$KEY.pub")
ssh_pwauth: false
EOF
  printf 'instance-id: isetup-%s\nlocal-hostname: isetup-%s\n' "$distro" "$distro" > "$dir/meta-data"
  genisoimage -quiet -output "$VMS/$distro-seed.img" -volid cidata -joliet -rock \
    "$dir/user-data" "$dir/meta-data"
  rm -rf "$dir"
}

wait_ssh() {
  echo "waiting for ssh on port $PORT ..."
  for _ in $(seq 1 60); do
    if ssh_vm true 2>/dev/null; then echo "vm $distro is up"; return 0; fi
    sleep 3
  done
  echo "vm $distro did not come up; see $VMS/$distro-console.log" >&2
  return 1
}

vm_up() {
  config; ensure_key; ensure_base; ensure_disk; make_seed
  if ssh_vm true 2>/dev/null; then
    echo "vm $distro already up"
  else
    echo "starting vm $distro (ssh port $PORT) ..."
    ( cd "$VMS" && setsid nohup qemu-system-x86_64 -enable-kvm -cpu host -m 4096 -smp 4 \
        -drive file="$distro.qcow2,if=virtio" \
        -drive file="$distro-seed.img,format=raw,if=virtio" \
        -netdev "user,id=n0,hostfwd=tcp::${PORT}-:22" -device virtio-net-pci,netdev=n0 \
        -display none -serial "file:$distro-console.log" -monitor none \
        > "$distro-qemu.log" 2>&1 & echo $! > "$distro.pid" )
  fi
  wait_ssh
  ( cd "$ROOT" && cargo build --release -q )
  echo "copying payload (binary, templates, example.isetup) ..."
  scp_vm "$ROOT/target/release/infinity-setup" "$ROOT/example.isetup" "$USER_NAME@localhost:~/"
  scp_vm -r "$ROOT/templates" "$USER_NAME@localhost:~/"
  ssh_vm "chmod +x ~/infinity-setup"
  echo "done. test with: scripts/vm-test.sh test $distro"
}

vm_test() {
  config
  ssh_vm "cd ~ && ./infinity-setup detect \
    && echo '--- plan ---' && ./infinity-setup plan example.isetup \
    && echo '--- apply ---' && ./infinity-setup apply example.isetup; echo APPLY_EXIT=\$?"
}

# Run an end-to-end script inside the VM. The script lives in tests/vm/ on the
# host, is copied to the VM, and executed there with bash.
vm_e2e() {
  config
  local script="${1:-}"
  if [ -z "$script" ]; then
    echo "usage: $0 e2e <distro> <tests/vm/script.sh>" >&2
    exit 2
  fi
  if [ ! -f "$ROOT/$script" ]; then
    echo "script not found: $ROOT/$script" >&2
    exit 2
  fi
  local base
  base="$(basename "$script")"
  scp_vm "$ROOT/$script" "$ROOT/tests/vm/lib.sh" "$USER_NAME@localhost:~/"
  ssh_vm "chmod +x ~/$base && bash ~/$base"
}

vm_down() {
  config
  [ -f "$VMS/$distro.pid" ] && kill "$(cat "$VMS/$distro.pid")" 2>/dev/null || true
  pkill -f "file=$distro.qcow2" 2>/dev/null || true
  rm -f "$VMS/$distro.pid"
  echo "vm $distro stopped"
}

vm_status() {
  for d in fedora rocky ubuntu debian arch; do
    if pgrep -f "file=$d.qcow2" > /dev/null; then echo "$d: running"; else echo "$d: stopped"; fi
  done
}

case "$cmd" in
  up)     vm_up ;;
  test)   vm_test ;;
  e2e)   shift 2; vm_e2e "$@" ;;
  down)   vm_down ;;
  status) vm_status ;;
  ssh)    config; shift 2; if [ $# -gt 0 ]; then ssh_vm "$@"; else ssh_vm; fi ;;
  *)      echo "usage: $0 {up|test|e2e|down|status} <distro> [script] | ssh <distro> [cmd...]" >&2; exit 2 ;;
esac
