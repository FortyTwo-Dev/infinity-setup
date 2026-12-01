#!/usr/bin/env bash
# @module: packages
# @distro: arch

# @verb: update
# @description: Refresh package databases
# @requires: sudo
pacman -Sy

# @verb: upgrade
# @description: Upgrade all packages
# @requires: sudo
pacman -Su --noconfirm

# @verb: install
# @description: Install packages
# @requires: sudo
pacman -S --noconfirm @{packages}

# @verb: remove
# @description: Remove packages
# @requires: sudo
pacman -R --noconfirm @{packages}
