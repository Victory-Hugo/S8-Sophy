#!/usr/bin/env bash
# Run the precision-boundary tests inside Windows through WSL interop.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -d .local/mingw/usr/bin ]]; then export PATH="$PWD/.local/mingw/usr/bin:$PATH"; fi
mkdir -p scratch
temp=$(mktemp -d scratch/win-precision.XXXXXXXX)
trap 'rm -rf -- "$temp"' EXIT
rustc --edition 2024 --test --target x86_64-pc-windows-gnu -C linker=x86_64-w64-mingw32-gcc -O \
  crates/model/src/precision.rs -o "$temp/precision.exe"
"$temp/precision.exe" --test-threads=1
