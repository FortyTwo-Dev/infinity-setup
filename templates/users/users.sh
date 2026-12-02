#!/usr/bin/env bash
# @module: users
# Account lifecycle (ADR-0011). One command per account: useradd, usermod,
# groupadd and userdel take a single login or group per invocation. The
# execution order comes from contract.toml, not from this file.

# @verb: group
# @description: Create a group
# @requires: sudo
# @exit-codes: 9
groupadd @{name}

# @verb: user
# @description: Create a login and its private group
# @requires: sudo
# @exit-codes: 9
useradd -m -U @{name}

# @verb: user-system
# @description: Create a system login and its private group
# @requires: sudo
# @exit-codes: 9
useradd -r -m -U @{name}

# @verb: group-gid
# @description: Set a group GID
# @requires: sudo
groupmod -g @{gid} @{name}

# @verb: user-uid
# @description: Set a login UID
# @requires: sudo
usermod -u @{uid} @{name}

# @verb: user-gid
# @description: Set a login primary group
# @requires: sudo
usermod -g @{gid} @{name}

# @verb: user-home
# @description: Set a login home directory
# @requires: sudo
usermod -d '@{home}' -m @{name}

# @verb: user-chown
# @description: Make the login own its home after a uid change
# @requires: sudo
chown -Rh -- '@{name}:' '@{home}'

# @verb: user-shell
# @description: Set a login shell
# @requires: sudo
usermod -s '@{shell}' @{name}

# @verb: user-groups
# @description: Add supplementary groups
# @requires: sudo
usermod -aG @{groups} @{name}

# @verb: user-lock
# @description: Lock the login password
# @requires: sudo
usermod -L @{name}

# @verb: user-subuid
# @description: Assign subordinate UID ranges
# @requires: sudo
{ test -e /etc/subuid || touch /etc/subuid; } && { cut -d: -f1 /etc/subuid | grep -qxF -- '@{name}' || usermod --add-subuids @{start}-@{end} @{name}; }

# @verb: user-subgid
# @description: Assign subordinate GID ranges
# @requires: sudo
{ test -e /etc/subgid || touch /etc/subgid; } && { cut -d: -f1 /etc/subgid | grep -qxF -- '@{name}' || usermod --add-subgids @{start}-@{end} @{name}; }

# @verb: user-linger
# @description: Enable lingering so the user manager starts at boot
# @requires: sudo
loginctl enable-linger @{name}

# @verb: user-linger-disable
# @description: Disable lingering
# @requires: sudo
# @exit-codes: 1
loginctl disable-linger @{name}

# @verb: user-terminate
# @description: Terminate the user's sessions, processes and user manager
# @requires: sudo
loginctl terminate-user @{name}; pkill -u @{name} || true; sleep 1

# @verb: user-remove
# @description: Remove a login and its home
# @requires: sudo
# @exit-codes: 6
userdel -r @{name}

# @verb: user-remove-keep-home
# @description: Remove a login and keep its home
# @requires: sudo
# @exit-codes: 6
userdel @{name}

# @verb: group-remove
# @description: Remove a group
# @requires: sudo
# @exit-codes: 6
groupdel @{name}
