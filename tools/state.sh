#!/usr/bin/env bash
set -euo pipefail
mkdir -p reports
tmp=$(mktemp reports/STATE.XXXXXX)
if test -f reports/STATE.md; then cat reports/STATE.md >> "$tmp"; fi
printf '\n%s UTC %s | %s\n' "$(date -u '+%F %T')" "$(git rev-parse --short HEAD)" "$*" >> "$tmp"
mv "$tmp" reports/STATE.md
