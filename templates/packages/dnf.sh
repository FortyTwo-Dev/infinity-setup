#!/usr/bin/env bash
# @module: packages
# @distro: fedora

# @verb: update
# @description: Check for available updates
# @exit-codes: 100
dnf check-update

# @verb: upgrade
# @description: Upgrade all packages
# @requires: sudo
dnf upgrade -y

# @verb: install
# @description: Install packages
# @requires: sudo
dnf install -y @{packages}

# @verb: remove
# @description: Remove packages
# @requires: sudo
dnf remove -y @{packages}

# @verb: autoremove
# @description: Remove unused dependencies
# @requires: sudo
dnf autoremove -y
