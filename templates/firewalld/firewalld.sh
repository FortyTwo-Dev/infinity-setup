#!/usr/bin/env bash
# @module: firewalld
# Permanent rules: one command per manifest entry, then an optional reload so
# the runtime config picks them up. The execution order comes from
# contract.toml (removals, forward, additions, reload), not from this file.

# @verb: forward
# @description: Add a permanent forward port
# @requires: sudo
firewall-cmd --permanent --add-forward-port=port=@{port}:proto=@{proto}:toport=@{to_port}

# @verb: remove-port
# @description: Close a permanent port
# @requires: sudo
firewall-cmd --permanent --remove-port='@{value}'

# @verb: remove-service
# @description: Remove a permanent service
# @requires: sudo
firewall-cmd --permanent --remove-service='@{value}'

# @verb: add-port
# @description: Open a permanent port
# @requires: sudo
firewall-cmd --permanent --add-port='@{value}'

# @verb: add-service
# @description: Allow a permanent service
# @requires: sudo
firewall-cmd --permanent --add-service='@{value}'

# @verb: add-rich-rule
# @description: Add a permanent rich rule
# @requires: sudo
firewall-cmd --permanent --add-rich-rule='@{value}'

# @verb: remove-port-zone
# @description: Close a permanent port in a zone
# @requires: sudo
firewall-cmd --permanent --zone=@{zone} --remove-port='@{value}'

# @verb: remove-service-zone
# @description: Remove a permanent service from a zone
# @requires: sudo
firewall-cmd --permanent --zone=@{zone} --remove-service='@{value}'

# @verb: remove-masquerade
# @description: Disable masquerade in a zone
# @requires: sudo
firewall-cmd --permanent --zone=@{zone} --remove-masquerade

# @verb: forward-zone
# @description: Add a permanent forward port in a zone
# @requires: sudo
firewall-cmd --permanent --zone=@{zone} --add-forward-port=port=@{port}:proto=@{proto}:toport=@{to_port}

# @verb: add-port-zone
# @description: Open a permanent port in a zone
# @requires: sudo
firewall-cmd --permanent --zone=@{zone} --add-port='@{value}'

# @verb: add-service-zone
# @description: Allow a permanent service in a zone
# @requires: sudo
firewall-cmd --permanent --zone=@{zone} --add-service='@{value}'

# @verb: masquerade
# @description: Enable masquerade in a zone
# @requires: sudo
firewall-cmd --permanent --zone=@{zone} --add-masquerade

# @verb: reload
# @description: Reload firewalld to apply the permanent rules
# @requires: sudo
firewall-cmd --reload

# @verb: query-port
# @description: Check whether a port is open
# @requires: sudo
# @exit-codes: 1
firewall-cmd --query-port='@{value}'

# @verb: query-service
# @description: Check whether a service is allowed
# @requires: sudo
# @exit-codes: 1
firewall-cmd --query-service='@{value}'

# @verb: query-port-zone
# @description: Check whether a port is open in a zone
# @requires: sudo
# @exit-codes: 1
firewall-cmd --zone=@{zone} --query-port='@{value}'

# @verb: query-service-zone
# @description: Check whether a service is allowed in a zone
# @requires: sudo
# @exit-codes: 1
firewall-cmd --zone=@{zone} --query-service='@{value}'
