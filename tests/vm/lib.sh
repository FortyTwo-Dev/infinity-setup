#!/usr/bin/env bash
# Shared helpers for the e2e scripts, copied next to the script by
# `vm-test.sh e2e`. Source it with:
#   source "$(dirname "$0")/lib.sh"

# Install a command with the host's package manager when it is missing.
ensure_cmd() {
  local cmd="$1"
  local package="${2:-$1}"
  command -v "$cmd" >/dev/null 2>&1 && return 0
  if command -v dnf >/dev/null 2>&1; then
    sudo dnf install -y "$package" >/dev/null
  elif command -v apt-get >/dev/null 2>&1; then
    sudo apt-get update -qq >/dev/null
    sudo apt-get install -y "$package" >/dev/null
  elif command -v pacman >/dev/null 2>&1; then
    sudo pacman -Sy --noconfirm "$package" >/dev/null
  else
    echo "missing $cmd and no known package manager" >&2
    return 1
  fi
}
