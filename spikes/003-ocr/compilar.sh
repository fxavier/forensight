#!/usr/bin/env bash
# Compila o leitor para WebAssembly, com SIMD de resultado fixo (sem «relaxed»), e o anfitrião.
set -euo pipefail
cd "$(dirname "$0")"
export CARGO_INCREMENTAL=0
RUSTFLAGS="-C target-feature=+simd128" cargo build --release -j3 --locked -p ocr-guest --target wasm32-unknown-unknown
cargo build --release -j3 --locked -p ocr-runner
