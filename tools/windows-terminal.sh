#!/usr/bin/env bash
# Run from WSL with Windows console interoperability. The host and console
# belong to this test and use inherited pipes only.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -d .local/mingw/usr/bin ]]; then export PATH="$PWD/.local/mingw/usr/bin:$PATH"; fi
host=$(mktemp -d scratch/terminal-XXXXXXXX)
trap 'rm -f -- "$host/host.exe"; rmdir -- "$host"' EXIT
x86_64-w64-mingw32-gcc -municode -O2 -Wall -Wextra -Werror -Wl,--no-insert-timestamp \
    -o "$host/host.exe" tools/windows_terminal.c
export PYTHONPATH="$PWD/.local/python${PYTHONPATH:+:$PYTHONPATH}"
/usr/bin/python3 -u tools/windows_terminal.py --exe "$1" --host "$host/host.exe" --out "$2"
