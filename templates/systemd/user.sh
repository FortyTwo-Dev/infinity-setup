#!/usr/bin/env bash
# @module: systemd
# Rootless variant (user_mode = true): drive the invoking user's systemd
# manager. Selected by the module via steps_for_in("user.sh").

# @verb: reload
# @description: Reload the user systemd manager
systemctl --user daemon-reload

# @verb: enable
# @description: Enable user units
# @unless: systemctl --user is-enabled @{packages}
systemctl --user enable @{packages}

# @verb: start
# @description: Start user units
# @unless: systemctl --user is-active @{packages}
systemctl --user start @{packages}

# @verb: restart
# @description: Restart user units
systemctl --user restart @{packages}

# @verb: restart-if-changed
# @description: Restart user units only when a file changed
systemctl --user restart @{packages}

# @verb: stop
# @description: Stop user units
systemctl --user stop @{packages}

# @verb: disable
# @description: Disable user units
systemctl --user disable @{packages}

# @verb: status
# @description: Show the status of user units
# @exit-codes: 3 4
systemctl --user status @{packages}

# @verb: is-active
# @description: Check whether user units are active
# @exit-codes: 3 4
systemctl --user is-active @{packages}

# @verb: is-enabled
# @description: Check whether user units are enabled
# @exit-codes: 1
systemctl --user is-enabled @{packages}
