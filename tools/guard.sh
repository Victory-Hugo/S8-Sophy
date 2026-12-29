#!/usr/bin/env bash
# Optional Linux guard for a whole local job, including its children and cache.
# No host settings, daemon configuration or root access are required.
set -euo pipefail
if (( $# < 2 )) || [[ ! $1 =~ ^[1-9][0-9]*$ ]]; then
  echo "usage: bash tools/guard.sh CAP_MiB COMMAND [ARG ...]" >&2
  exit 2
fi
cap_mib=$1
shift
read -r total available < <(awk '/^MemTotal:/{t=$2}/^MemAvailable:/{a=$2}END{print int(t/1024),int(a/1024)}' /proc/meminfo)
if (( cap_mib > total/4 || available < cap_mib + total/3 )); then
  printf 'Refusing local workload (MiB) requested=%s available=%s total=%s\n' "$cap_mib" "$available" "$total" >&2
  exit 75
fi
limit=$((cap_mib*1024*1024))
exec systemd-run --user --quiet --scope -p "MemoryMax=$limit" -p MemorySwapMax=0 \
  bash -c '
  set -euo pipefail
  p=/sys/fs/cgroup/$(cut -d: -f3 /proc/self/cgroup)
  [[ $(<"$p/memory.max") == "$1" && $(<"$p/memory.swap.max") == 0 ]] || exit 77
  echo "Local cgroup RAM ceiling $1 bytes, no swap" >&2
  shift
  trap '\''status=$?; echo "Memory peak bytes $(cat "$p/memory.peak" || echo unknown)" >&2; cat "$p/memory.events" >&2; exit "$status"'\'' EXIT
  "$@"
  ' sophy-guard "$limit" "$@"
