#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")/.."
case "$1" in log) ext=log;; tree) ext=trees;; *) exit 2;; esac
root="$PWD"
export PATH="$root/.local/bin:$PATH"
export CC=/usr/bin/cc CXX=/usr/bin/c++ CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/usr/bin/cc
stamp=$(date -u +%Y%m%d-%H%M%S)
d="reports/fuzz/$1-$stamp"
mkdir -p "$d" scratch/fuzz/"$1"
for file in tests/fixtures/inputs/*."$ext"; do
  head -c 4096 "$file" > "scratch/fuzz/$1/${file##*/}"
done
git rev-parse HEAD > "$d/commit"
echo "$$ $d"
cargo +nightly fuzz run "$1" "$root/scratch/fuzz/$1" -- -seed=20261229 -max_len=32768 -max_total_time="${2:-1801}" -rss_limit_mb=2048 -print_final_stats=1 >"$d/run.log" 2>&1
# A corpus is archived again in the evidence package. Keep local user and
# group names as well as directory timestamps out of its nested tar headers.
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -czf "$d/corpus.tar.gz" "scratch/fuzz/$1"
tail "$d/run.log"
