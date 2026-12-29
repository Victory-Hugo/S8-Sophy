#!/usr/bin/env bash
set -eu
source tools/linux-desktop-env.sh
export GDK_BACKEND=x11
unset WAYLAND_DISPLAY
# Window discovery opens short-lived X clients while xterm or the WebView
# connects. Keep this private display live across gaps between clients.
exec xvfb-run -a -s '-screen 0 1600x1000x24 -nolisten tcp -noreset' /usr/bin/dbus-run-session -- /usr/bin/python3 -u "$@"
