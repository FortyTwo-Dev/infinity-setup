#!/usr/bin/env bash
# @module: packages
# @distro: debian

# @verb: update
# @description: Update package index
# @requires: sudo
apt-get update

# @verb: upgrade
# @description: Upgrade all packages
# @requires: sudo
apt-get upgrade -y

# @verb: install
# @description: Install packages
# @requires: sudo
apt-get install -y @{packages}

# @verb: remove
# @description: Remove packages
# @requires: sudo
apt-get remove -y @{packages}

# @verb: autoremove
# @description: Remove unused dependencies
# @requires: sudo
apt-get autoremove -y
