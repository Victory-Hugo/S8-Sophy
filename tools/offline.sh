#!/usr/bin/env bash
# Core and terminal by default. Add --desktop if the native SDK is present.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $(uname -s) == Linux ]]; then source tools/linux-desktop-env.sh; fi
exec python3 tools/platform_build.py --offline "$@"
