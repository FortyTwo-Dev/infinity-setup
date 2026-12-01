#!/usr/bin/env bash
# @module: systemd
# Rootful variant (user_mode = false): drive the system manager as root.
# Selected by the module via steps_for_in("system.sh").

# @verb: reload
# @description: Reload the system manager
# @requires: sudo
systemctl daemon-reload

# @verb: start
# @description: Start system units
# @requires: sudo
systemctl start @{packages}

# @verb: restart
# @description: Restart system units
# @requires: sudo
systemctl restart @{packages}
