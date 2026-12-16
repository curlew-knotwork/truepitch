# TruePitch

## Status: TP-01–TP-08 implemented (browser live-mic PWA & WAV fixture harness ready for testing)

## Description
Offline-first, zero-allocation string inharmonicity (`B`) and microtonal tuning analyzer written in Rust and compiled to WebAssembly (`wasm32-unknown-unknown`) for browser `AudioWorklet` execution.

## What is TruePitch?

Most guitar and instrument tuners make a hidden assumption: that a vibrating string produces clean, mathematically perfect multiples of its fundamental note (2×, 3×, 4×, and so on). In reality, physical strings have stiffness—especially thicker, shorter, or older wound strings on guitars, basses, and pianos. That stiffness pushes upper overtones slightly sharp in a predictable curve known as **inharmonicity**. Standard tuners get fooled by those stretched overtones and tell you a string is out of tune when it is actually dead-on, or vice versa.

**TruePitch** is a high-precision pitch and tuning engine designed around real string physics. Instead of guessing from a single frequency peak, it tracks multiple overtones across a note, solves for the string's exact stiffness curve, and separates true pitch from physical overtone stretch. Alongside standard 12-tone equal temperament, it natively reads **Scala (`.scl`)** tuning files so you can accurately tune and measure microtonal scales, historical temperaments, and custom fretboards.

Under the hood, TruePitch is built in Rust to run completely offline in a web browser via WebAssembly—with zero audio leaving your device and zero memory allocations during live audio processing, keeping real-time tuning smooth and glitch-free.

## Workspace Layout

- `crates/truepitch-core`: Pure, `#![forbid(unsafe_code)]` DSP and Scala (`.scl`) pitch-evaluation engine.
- `crates/truepitch-wasm`: Thin `wasm-bindgen` FFI boundary exposing `truepitch-core` to JavaScript and `AudioWorklet`.
- `SPEC.md`: Mathematical and API specification.
- `BACKLOG.md`: Sequential TDD implementation tickets.
- `AGENTS.md` / `CLAUDE.md`: Repository engineering invariants and quality gates.

## Prerequisites

Ensure your environment includes the following tools before running make targets or ./scripts/*:

- Rust toolchain (cargo / rustup): Required to build and test the workspace, plus the Wasm target:
  - rustup target add wasm32-unknown-unknown
  - wasm-bindgen-cli (wasm-bindgen): Required by make pkg to generate web-harness/pkg (--target web):
    cargo install wasm-bindgen-cli
  - Ensure $HOME/.cargo/bin is on your PATH.
    python3: Required by make serve-harness to serve the repository over local HTTP ([http://127.0.0.1:8080](http://127.0.0.1:8080)).
  - Audio decoder (ffmpeg, sox, mpg123, or cvlc): Required by ./scripts/local-wav-fixture.sh and ./scripts/wget-wav-fixture.sh (make fixture / make fetch-fixture) to transcode audio inputs (such as .mp3 or .wav) into mono 16-bit PCM WAV files.
  
## Helpful for local testing
- .wav or .mp3 sound samples for testing
- Ubuntu: ffmpeg to turn .mp3 to .wav
- nodejs to test webassembly

## Development, Fixtures, and Browser Harness
### Scripts (./scripts)
- ./scripts/local-wav-fixture.sh <audio.(wav|mp3)> [output.wav] [sample_rate_hz] — Transcodes a local audio file to mono 16-bit PCM WAV (with optional output path and sample rate) and runs optional_real_wav_fixture_check with TRUEPITCH_TEST_WAV set.
- ./scripts/wget-wav-fixture.sh <audio-url> [output.wav] [sample_rate_hz] — Downloads an audio URL (such as .mp3 or .wav) via wget or curl, normalizes it to mono 16-bit PCM WAV, and runs optional_real_wav_fixture_check.
- ./scripts/verify-tp07.sh [repo_root] — Runs host workspace tests, the test.wav fixture check (when present), strict workspace Clippy (-D warnings), wasm32-unknown-unknown check and Clippy lints, and node --check on web-harness scripts.

## Makefile Targets

```
make verify
make fixture SRC=path/to/audio.mp3 [OUT=./test.wav] [SR=48000]
make fetch-fixture URL=https://example.com/audio.mp3 [OUT=./test.wav] [SR=48000]
make pkg
make web-pkg
make serve-harness
make serve-web
```

## Browser AudioWorklet Harness

AudioWorklet.addModule() requires a secure origin such as [http://127.0.0.1](http://127.0.0.1) rather than file://.

