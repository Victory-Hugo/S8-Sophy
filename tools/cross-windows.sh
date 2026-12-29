#!/usr/bin/env bash
# Linux to 64-bit Windows using the pinned Rust toolchain, MinGW and installed
# npm dependencies. This builds the client only. Test it on Windows separately.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -d .local/mingw/usr/bin ]]; then export PATH="$PWD/.local/mingw/usr/bin:$PATH"; fi
triple=x86_64-pc-windows-gnu
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc
export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++
export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
export CC=/usr/bin/cc CXX=/usr/bin/c++
export RUSTFLAGS="--remap-path-prefix=$HOME/.cargo/registry/src=vendor --remap-path-prefix=$HOME=. --remap-path-prefix=$PWD=."
jobs=${CARGO_BUILD_JOBS:-3}
export SOPHY_CLI_TARGET="${SOPHY_CLI_TARGET:-$PWD/target}"
export SOPHY_DESKTOP_TARGET="${SOPHY_DESKTOP_TARGET:-$PWD/scratch/windows-target-desk}"
command -v "$CC_x86_64_pc_windows_gnu"
(cd apps/desktop; npm run build)
cargo build --release --locked --offline -j "$jobs" --target "$triple" --target-dir "$SOPHY_CLI_TARGET"
cargo build --release --locked --offline -j "$jobs" --target "$triple" --target-dir "$SOPHY_DESKTOP_TARGET" \
    --manifest-path apps/desktop/src-tauri/Cargo.toml
bash tools/install-windows.sh "${1:-bin}"
