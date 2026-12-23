#!/usr/bin/env bash
# Linux/macOS: gera fixtures, compila o guest e corre todos os critérios automáticos.
set -euo pipefail
cd "$(dirname "$0")"
python3 fixtures/gen.py fixtures/out
python3 fixtures/seeds.py fixtures/seeds
(cd crates/guest && CARGO_TARGET_DIR=../../target-wasm cargo build --release --target wasm32-unknown-unknown)
cargo test --release -p runner -p vault --tests
cargo build --release -p runner
./target/release/runner check fixtures/out
python3 fixtures/score.py
./target/release/runner fuzz fixtures/seeds native "${FUZZ_NATIVO:-1000000}" 10
./target/release/runner fuzz fixtures/seeds sandbox "${FUZZ_SANDBOX:-10000}" 12
