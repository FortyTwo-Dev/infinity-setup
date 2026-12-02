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

# @verb: stop
# @description: Stop user units
systemctl --user stop @{packages}

# @verb: disable
# @description: Disable user units
systemctl --user disable @{packages}
