#!/usr/bin/env bash
# @module: systemd
# Rootful variant (user_mode = false): drive the system manager as root.
# Selected by the module via steps_for_in("system.sh").

# @verb: reload
# @description: Reload the system manager
# @requires: sudo
systemctl daemon-reload

# @verb: enable
# @description: Enable system units
# @requires: sudo
# @unless: systemctl is-enabled @{packages}
systemctl enable @{packages}

# @verb: start
# @description: Start system units
# @requires: sudo
# @unless: systemctl is-active @{packages}
systemctl start @{packages}

# @verb: restart
# @description: Restart system units
# @requires: sudo
systemctl restart @{packages}

# @verb: restart-if-changed
# @description: Restart system units only when a file changed
# @requires: sudo
systemctl restart @{packages}

# @verb: stop
# @description: Stop system units
# @requires: sudo
systemctl stop @{packages}

# @verb: disable
# @description: Disable system units
# @requires: sudo
systemctl disable @{packages}

# @verb: status
# @description: Show the status of system units
# @requires: sudo
# @exit-codes: 3 4
systemctl status @{packages}

# @verb: is-active
# @description: Check whether system units are active
# @requires: sudo
# @exit-codes: 3 4
systemctl is-active @{packages}

# @verb: is-enabled
# @description: Check whether system units are enabled
# @requires: sudo
# @exit-codes: 1
systemctl is-enabled @{packages}
