#!/usr/bin/env bash
# @module: firewalld
# Permanent forward ports (one step per [[firewalld.forward]] entry), then an
# optional reload so the runtime config picks them up.

# @verb: forward
# @description: Add a permanent forward port
# @requires: sudo
firewall-cmd --permanent --add-forward-port=port=@{port}:proto=@{proto}:toport=@{to_port}

# @verb: reload
# @description: Reload firewalld to apply the permanent rules
# @requires: sudo
firewall-cmd --reload
