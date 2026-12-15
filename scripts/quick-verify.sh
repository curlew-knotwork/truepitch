#!/bin/bash

cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check -p truepitch-wasm --target wasm32-unknown-unknown
