# AGENTS.md — TruePitch Engineering Contract

## 1. Crate Boundaries
- `crates/truepitch-core`: Pure Rust library (`std` allowed; `#![forbid(unsafe_code)]`). No browser, I/O, or OS audio dependencies.
- `crates/truepitch-wasm`: Thin `wasm-bindgen` wrapper over `truepitch-core`. Keep DSP and scale math in `truepitch-core`.
- `web/`: Offline-first PWA UI and `AudioWorklet` bridge.

## 2. Verification Commands
Run before committing code changes:
- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo check -p truepitch-wasm --target wasm32-unknown-unknown`

When a change touches `web/` or the wasm boundary, also run `make test-web` (needs `wasm-bindgen` and Node 20+).

## 3. Engineering Rules
- **Workspace Clippy lints:** Set `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `todo = "deny"`, and `unreachable = "deny"` in `[workspace.lints.clippy]`.
- **Typed domain errors:** Fallible public functions in `truepitch-core` return `Result<T, TruePitchError>` (aligning any doc references to the canonical error enum in `crates/truepitch-core/src/error.rs`) where it implements `std::error::Error` and `std::fmt::Display`. Document `Err` cases in doc comments.
- **Zero-allocation frame path:** Frame-processing entry points take caller-owned input slices and pre-allocated state/scratch buffers with no heap allocations during frame analysis (verified by `crates/truepitch-core/tests/zero_alloc.rs`).
- **Concrete numeric types:** Keep numeric sample, frequency (`Hz`), cents, ratio, and inharmonicity `B` types aligned across `SPEC.md` and `truepitch-core` (`f64` across DSP/frequency math, and matching sample slice types to `DspAnalyzer` / `SPEC.md`). Avoid generic float traits unless required by `SPEC.md`.
- **Approved dependencies:** Add new crates to `Cargo.toml` only when called for in `SPEC.md` or `BACKLOG.md`.

## 4. Testing
- Write tests alongside new modules covering normal inputs, boundary values, and invalid/non-finite inputs defined in `SPEC.md`.

## 5. Engineering & Collaboration Guardrails
- **Inspect actual definitions before writing code:** Never guess enum variant payloads, struct fields, trait bounds, or public signatures from memory or summaries. Always read the target file(s) (`lib.rs`, `Cargo.toml`, config/error modules) first so generated code matches real types on the first pass.
- **Deliver complete, atomic multi-file changes:** When adding a module, dependency, or API, provide all required edits across `Cargo.toml`, `lib.rs`, and implementation/test files together—never partial snippets that leave unresolved imports or wiring gaps.
- **Zero `as` casts without explicit bounds + Clippy awareness:** Avoid raw `as` casts where `TryFrom` / checked arithmetic works; where a float-to-integer conversion is required after explicit finiteness/range checks, handle `clippy::cast_possible_truncation` and `clippy::cast_sign_loss` deliberately and run `cargo clippy --workspace --all-targets -- -D warnings`.
- **No panics or `TryFromIntError` traps in tests:** Use `Result<(), Box<dyn std::error::Error>>` (`?`) and bounded/masked test inputs so synthetic signals and RNG generators cannot overflow integer conversions.
- **Ground DSP test tolerances in bin physics:** Derive frequency and seed tolerances from actual bin spacing (`df = sample_rate_hz / frame_size`) and window/interpolation bias rather than arbitrary small constants.
- **State execution boundaries clearly:** Since file/command execution happens in the user's shell unless provided here, structure changes so they can be applied and verified (`cargo test`, `cargo clippy`, `wasm32` check) in a single pass.
