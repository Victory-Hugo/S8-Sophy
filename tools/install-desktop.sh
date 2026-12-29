#!/usr/bin/env bash
# Install a local Linux development build, keeping the old executable until
# both compilation and the copy finish successfully.
set -euo pipefail
cd "$(dirname "$0")/.."
if (( $# > 1 )); then echo 'Usage: bash tools/install-desktop.sh [compiled-binary]' >&2;exit 2;fi
if (( $# == 0 )); then
  (cd apps/desktop && npm ci --no-audit --no-fund && npm run build)
  cargo build -j "${CARGO_BUILD_JOBS:-6}" --locked --release --manifest-path apps/desktop/src-tauri/Cargo.toml
  source_bin="${CARGO_TARGET_DIR:-apps/desktop/src-tauri/target}/release/sophy-desktop"
else
  source_bin="$1"
fi
mkdir -p bin
if [[ -L bin || -L bin/sophy-desktop || -d bin/sophy-desktop ]];then
  echo 'Cannot install over a symlink or directory' >&2; exit 2
fi
staging=$(mktemp bin/desktop-install-XXXXXXXX)
trap 'rm -f -- "$staging"' EXIT
install -m 755 "$source_bin" "$staging"
cmp "$source_bin" "$staging"
mv -f "$staging" bin/sophy-desktop
printf 'Installed ./bin/sophy-desktop\n'
