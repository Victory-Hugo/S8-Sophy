#!/usr/bin/env bash
set -euo pipefail
mkdir -p .local
python3 -m pip install --target .local/python pyte==0.8.2 pexpect==4.9.0
rustup toolchain install nightly --profile minimal
cargo +nightly install --locked --root "$PWD/.local" cargo-fuzz
