#!/usr/bin/env bash
# Run Windows Node and the installed WebView2 host on Windows via WSL interop.
# Keep binaries and evidence inside the project. No user SSH settings required.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# != 2 && $# != 3 && ! ( $# == 4 && ( ${3:-} == --real || ${3:-} == --analysis ) ) ]];then echo 'usage: bash tools/windows-test.sh bin reports/new-windows-attempt' >&2;exit 2;fi
if command -v node.exe >/dev/null;then
  win_node=$(command -v node.exe)
else
  ps=/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe
  path=$("$ps" -NoProfile -NonInteractive -Command '(Get-Command node.exe).Source' | tr -d '\r\n')
  win_node=$(wslpath -u "$path")
fi
test -x "$win_node"
"$win_node" tools/windows_desktop.cjs "$@"
