#!/bin/bash
set -euo pipefail
export MACOSX_DEPLOYMENT_TARGET=14.0
export RUSTFLAGS="--remap-path-prefix=$PWD=/src --remap-path-prefix=$HOME=/build --remap-path-prefix=/Users=/build --remap-path-prefix=/workspace=/src"
cargo build --locked --release --bin WonRun --target aarch64-apple-darwin
python3 package.py aarch64-apple-darwin
