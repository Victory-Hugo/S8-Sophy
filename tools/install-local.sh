#!/usr/bin/env bash
# Build once and atomically replace the development executable on this filesystem.
set -euo pipefail
cd "$(dirname "$0")/.."
if (( $# > 1 )); then echo 'Usage: bash tools/install-local.sh [compiled-binary]' >&2; exit 2; fi
if (( $# == 0 )); then
  cargo build --release --locked -p sophy
  source_bin="${CARGO_TARGET_DIR:-target}/release/sophy"
else
  source_bin="$1"
fi
mkdir -p bin
if [[ -L bin || -L bin/sophy || -d bin/sophy ]]; then
  echo 'Refusing to install over a symlink or a directory' >&2
  exit 2
fi
staging=$(mktemp bin/.sophy-install-XXXXXXXX)
trap 'rm -f -- "$staging"' EXIT
install -m 755 "$source_bin" "$staging"
"$staging" --version
"$staging" analyse --compat beastx --burnin-samples 0 --format json tests/fixtures/inputs/stats4.log | grep -F '"median": 2.0'
mv -f "$staging" bin/sophy
printf 'Installed %s\n' ./bin/sophy
