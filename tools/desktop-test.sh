#!/usr/bin/env bash
set -eu
source tools/linux-desktop-env.sh
export GDK_BACKEND=x11
unset WAYLAND_DISPLAY
exec xvfb-run -a -s '-screen 0 1600x1000x24 -nolisten tcp' /usr/bin/dbus-run-session -- /usr/bin/python3 -u "$@"
