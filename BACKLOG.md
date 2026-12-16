# BACKLOG.md — TruePitch v1.0 TDD Tickets

Rules for all tickets:
- Follow `AGENTS.md` and `CLAUDE.md` strictly.
- Write failing tests first, implement minimal code to pass, then run all `AGENTS.md` Section 2 verification gates.

---

## TP-01: Workspace Skeleton and Clippy Gates
- **Spec ref:** `AGENTS.md` Sections 1-3, `SPEC.md` Section 3.1
- **Scope:** Initialize Cargo workspace with `crates/truepitch-core` and `crates/truepitch-wasm`. Configure `[workspace.lints.clippy]` with `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `todo = "deny"`, and `unreachable = "deny"`. Add `#![forbid(unsafe_code)]` to `truepitch-core`.
- **Tests:** Workspace builds cleanly and a unit test verifies `TruePitchError` implements `std::fmt::Display` and `std::error::Error`.
- **Done when:** All three `AGENTS.md` Section 2 commands exit 0.

## TP-02: `AnalyzerConfig` Validation and `TruePitchError`
- **Spec ref:** `SPEC.md` Sections 2.2, 3.2
- **Scope:** Implement `TruePitchError` (`Display` + `Error`), `AnalyzerConfig::new(...)` / `validate(&self)`, and defaults (`min_freq_hz: 50.0`, `max_freq_hz: 2000.0`, `max_partials: 8`, `noise_floor_db: -60.0`).
- **Tests:** Valid configs pass; out-of-range sample rates, non-power-of-two or out-of-range `frame_size`, inverted `min_freq_hz >= max_freq_hz`, `max_freq_hz >= sample_rate_hz / 2.0`, invalid `max_partials` (`< 3` or `> 16`), `noise_floor_db >= 0.0`, and `NaN`/`Inf` fields return `Err(TruePitchError::InvalidConfig(_))`.

## TP-03: Scala `.scl` Parser and Pitch Ratio Evaluator
- **Spec ref:** `SPEC.md` Sections 2.3-2.4, 3.2-3.3
- **Scope:** Implement `ScalaScale::from_scl(&str)` and `ScalaScale::nearest_target(measured_hz, ref_hz)`. Support comments (`!`), blank lines, note count `K` (`1..=128`), ratio (`p/q` or integer `p`), and cents (`.`).
- **Tests:** Parse 12-TET and 5-limit JI `.scl` inputs; verify cent/ratio math within `1e-9`; test malformed note counts, negative/zero denominators, `NaN`/`Inf`, and non-positive frequencies returning `ScalaParseError` or `InvalidConfig`.

## TP-04: `ScratchBuffer` Initialization and Zero-Allocation Harness
- **Spec ref:** `AGENTS.md` Section 3, `SPEC.md` Sections 3.2-3.3
- **Scope:** Add `rustfft = "6"` to `truepitch-core`. Implement `ScratchBuffer::new(&AnalyzerConfig)` planning the FFT and pre-allocating internal buffers. Add a test-only `GlobalAlloc` counter verifying zero heap allocations on hot-path calls.
- **Tests:** `ScratchBuffer::new` succeeds for valid configs and rejects invalid configs; allocation counter asserts `0` allocations, reallocations, and deallocations during a hot-path scratch reset call.

## TP-05: Frame Pre-Checks, RMS, and Fundamental (`f0`) Estimation
- **Spec ref:** `SPEC.md` Sections 2.1, 2.5, 3.2-3.3, 4
- **Scope:** Implement input validation (`NonFiniteInput`, `FrameLengthMismatch`, `SignalBelowNoiseFloor`), RMS calculation in dBFS, symmetric Hann-windowed FFT magnitude spectrum, and Harmonic Product Spectrum (HPS, factors `r` in `{1, 2, 3, 4}`) + 3-point parabolic interpolation for `f0` in `[min_freq_hz, max_freq_hz]`. Include a deterministic test signal generator (`#[cfg(test)]`).
- **Tests:** Reject `NaN`/`Inf`, wrong buffer lengths, and quiet/silent frames; recover pure tones and missing-fundamental harmonic tones across `[65.0, 1000.0] Hz` within `0.15` cents; assert zero heap allocations. (The `0.15`-cent tolerance has no test; `SPEC.md` section 4.1 records the accuracy actually measured.)

## TP-06: Partial Peak Extraction and Weighted Inharmonicity (`B`) Fit
- **Spec ref:** `SPEC.md` Sections 2.1-2.2, 2.5, 3.2-3.3, 4
- **Scope:** Locate harmonic peaks (`n = 1 .. N`) within `+/- 3%` (at least `+/- 2` bins) of `n * f0_seed` with 3-point parabolic peak refinement, run weighted linear regression of `(fn / n)^2` against `n^2`, and return `FrameAnalysis { fundamental_hz, inharmonicity_b, partials_used, rms_db }`.
- **Tests:** Synthetic stiff-string signals (`B` in `[1e-4, 5e-3]`, 6 partials, `f0` in `[82.41, 440.0] Hz`) meet `SPEC.md` Section 4 tolerances; test `InsufficientPartials` and `UnphysicalInharmonicity`; assert zero heap allocations.

## TP-07: `truepitch-wasm` Bindings
- **Spec ref:** `AGENTS.md` Section 1, `SPEC.md` Section 3.3
- **Scope:** Expose `AnalyzerConfig`, `ScratchBuffer`, `ScalaScale`, and `analyze_frame` through `crates/truepitch-wasm` via `wasm-bindgen`, with zero DSP or scale math in `truepitch-wasm`.
- **Tests:** `cargo check -p truepitch-wasm --target wasm32-unknown-unknown` and `cargo clippy --workspace --all-targets -- -D warnings` pass with zero warnings.

## TP-08: Offline PWA Shell and `AudioWorklet` Bridge
- **Spec ref:** `AGENTS.md` Section 1, `SPEC.md` Section 1
- **Scope:** Scaffold minimal `web/` files (`index.html`, `manifest.json`, service worker for offline caching, and `AudioWorklet` processor calling `truepitch-wasm`).
- **Tests:** Manual offline browser check and existing workspace verification commands exit 0.

## TP-09: Low-String Alias Disambiguation, Signal Diagnostics, and Release Tagging
- **Spec ref:** `SPEC.md` Sections 2.5, 3.2–3.3, 4; `AGENTS.md` Sections 2–4
- **Scope:** Harden `estimate_f0_seed_hps` in `truepitch-core` against octave (`2x`/`4x`) and fifth (`1.5x`/`3x`) aliases on weak-fundamental `< 100 Hz` guitar/bass strings without heap allocations; expose `partials_used` and `rms_db` on `WasmPitchSession`; use `frameSize = 16384` and show partial-count/level diagnostics in `web/`; add workspace package metadata and tag `v0.1.0`.
- **Tests:** Weak-fundamental `87.31 Hz` (guitar F2) and `43.65 Hz` (bass F1) synthetic stiff-string tests recover true `f0` with zero heap allocations; existing tolerances and all `AGENTS.md` Section 2 gates pass.
