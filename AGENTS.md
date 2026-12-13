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

## 3. Engineering Rules
- **Workspace Clippy lints:** Set `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `todo = "deny"`, and `unreachable = "deny"` in `[workspace.lints.clippy]`.
- **Typed domain errors:** Fallible public functions in `truepitch-core` return `Result<T, DomainError>` where `DomainError` implements `std::error::Error` and `std::fmt::Display`. Document `Err` cases in doc comments.
- **Zero-allocation frame path:** Frame-processing entry points take caller-owned input slices and a pre-allocated scratch buffer (`&mut ScratchBuffer`) with no heap allocations during frame analysis (verified via test once implemented).
- **Concrete numeric types:** Use `f32` for PCM samples and `f64` for frequencies (`Hz`), cents, ratios, and inharmonicity `B`. Avoid generic float traits unless required by `SPEC.md`.
- **Approved dependencies:** Add new crates to `Cargo.toml` only when called for in `SPEC.md` or `BACKLOG.md`.

## 4. Testing
- Write tests alongside new modules covering normal inputs, boundary values, and invalid/non-finite inputs defined in `SPEC.md`.
