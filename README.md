# TruePitch

## Status: work-in-progress, not working yet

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

- Rust stable toolchain with the `wasm32-unknown-unknown` target installed:
  ```bash
  rustup target add wasm32-unknown-unknown
