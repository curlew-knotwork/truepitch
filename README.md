# TruePitch

Offline-first, zero-allocation string inharmonicity (`B`) and microtonal tuning analyzer written in Rust and compiled to WebAssembly (`wasm32-unknown-unknown`) for browser `AudioWorklet` execution.

## Workspace Layout

- `crates/truepitch-core`: Pure, `#![forbid(unsafe_code)]` DSP and Scala (`.scl`) pitch-evaluation engine.
- `crates/truepitch-wasm`: Thin `wasm-bindgen` FFI boundary exposing `truepitch-core` to JavaScript and `AudioWorklet`.
- `SPEC.md`: Mathematical and API specification.
- `BACKLOG.md`: Sequential TDD implementation tickets.
- `AGENTS.md` / `CLAUDE.md`: Repository engineering invariants and quality gates.

## Prerequisites

- Rust stable toolchain with the `wasm32-unknown-unknown` target installed:
  ```bash
  rustup target add wasm32-unknown-unknown
