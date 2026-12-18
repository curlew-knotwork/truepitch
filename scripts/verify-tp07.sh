#!/usr/bin/env bash
set -euo pipefail

ROOT="${1:-.}"
cd "$ROOT"

if [ ! -f "Cargo.toml" ]; then
  echo "Error: Cargo.toml not found in '$(pwd)'" >&2
  exit 2
fi

echo "==> 1. Workspace tests (all targets)"
cargo test --workspace --all-targets

if [ -f "test.wav" ]; then
  echo "==> 2. Real WAV fixture check (test.wav)"
  TRUEPITCH_TEST_WAV="$(pwd)/test.wav" cargo test -p truepitch-wasm --test fixtures optional_real_wav_fixture_check -- --nocapture
else
  echo "==> 2. Skipping real WAV fixture check (test.wav not found in $(pwd))"
fi

echo "==> 3. Workspace Clippy (-D warnings)"
cargo clippy --workspace --all-targets -- -D warnings

echo "==> 4. wasm32-unknown-unknown check & Clippy"
cargo check -p truepitch-wasm --target wasm32-unknown-unknown
cargo clippy -p truepitch-wasm --target wasm32-unknown-unknown -- -D warnings

if command -v node >/dev/null 2>&1; then
  if [ -f "web-harness/pitch-worklet.js" ] && [ -f "web-harness/main.js" ]; then
    echo "==> 5. Web harness JS syntax check"
    node --check web-harness/pitch-worklet.js
    node --check web-harness/main.js
    node --check web-harness/worklet-polyfills.js
  fi
  if [ -d "web" ]; then
    echo "==> 6. Web PWA JS syntax check"
    node --check web/app.js
    node --check web/scales.js
    node --check web/pitch-worklet.js
    node --check web/worklet-polyfills.js
    node --check web/sw.js
  fi
fi

if [ -f "scripts/build-pages.sh" ]; then
  echo "==> 7. Pages build script syntax check"
  bash -n scripts/build-pages.sh
fi

echo "==> All checks passed."
