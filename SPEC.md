# SPEC.md — TruePitch v1.0 Specification

## 1. Purpose & v1.0 Scope

TruePitch is a local-first acoustic string-inharmonicity analyzer and microtonal temperament tuner built in Rust and WebAssembly (`truepitch-core` and `truepitch-wasm`).

### In Scope (v1.0)
* Fundamental frequency ($f_0$) estimation for monophonic plucked or struck acoustic strings (guitar, mandolin, piano, bouzouki, harp) from mono `f32` PCM frames.
* Harmonic partial peak extraction ($n = 1 \dots N$) and inharmonicity coefficient ($B$) estimation via weighted linear regression of $(f_n / n)^2$ against $n^2$.
* Scala (`.scl`) temperament parsing and pitch-target evaluation, comparing measured frequencies and partials against scale degrees with cents-space period folding.
* Zero-allocation real-time frame analysis on the hot path in `truepitch-core`, exposed through `truepitch-wasm` to an offline-first PWA (`AudioWorklet` + partial/inharmonicity/cents display).

### Explicit Non-Goals (Out of Scope for v1.0)
* Polyphonic chord transcription or multi-instrument source separation.
* Audio file decoding or encoding (WAV, MP3, FLAC I/O stays outside `truepitch-core`).
* Scala (`.kbm`) keyboard mapping files (v1.0 evaluates relative to a configurable reference root frequency `root_hz`).
* Cloud sync, user accounts, telemetry, or network requests.
* Real-time audio synthesis or playback engine.

---

## 2. Physics, Signal Processing & Parsing Definitions

### 2.1 Stiff-String Inharmonicity Model
Partial frequencies $f_n$ (in $\text{Hz}$) of a stiff string follow the Fletcher-Rossing relation:

$$f_n = n \cdot f_0 \sqrt{1 + B n^2}$$

where:
* $n \in \{1, 2, \dots, N\}$ is the partial index ($n = 1$ is the fundamental).
* $f_0 > 0$ is the ideal zero-stiffness fundamental frequency in $\text{Hz}$.
* $B \ge 0$ is the dimensionless inharmonicity coefficient (typical magnitudes range from $\sim 10^{-5}$ on thin guitar strings up to $\sim 10^{-2}$ on short bass piano strings).

### 2.2 Linearized Regression for $f_0$ and $B$
Squaring $f_n / n$ yields a linear relation $y_n = a + b x_n$:

$$\left(\frac{f_n}{n}\right)^2 = f_0^2 + (f_0^2 B)\,n^2$$

with:
* $x_n = n^2$
* $y_n = (f_n / n)^2$
* $a = f_0^2$
* $b = f_0^2 B$

Estimation rules:
* Require at least 3 valid detected partials above the configured noise floor.
* Solve weighted linear least squares (weights = partial peak linear magnitude) to obtain intercept $a$ and slope $b$.
* If $a \le 0$ or $b < -10^{-9}$, return `TruePitchError::UnphysicalInharmonicity { b }`.
* If $-10^{-9} \le b < 0$, clamp $b$ to `0.0` (numerical noise floor around zero stiffness); otherwise set $b$ to the fitted value.
* Recover $f_0 = \sqrt{a}$ and $B = b / a$.

### 2.3 Cents Deviation
For positive finite measured frequency $f_{\text{meas}}$ and target frequency $f_{\text{target}}$, signed deviation in cents is:

$$\Delta c = 1200 \cdot \log_2\!\left(\frac{f_{\text{meas}}}{f_{\text{target}}}\right)$$

### 2.4 Scala (`.scl`) Parsing & Pitch Evaluation Rules
* **Cold vs. Hot Allocation Split:** `.scl` parsing allocates scale ratios (`Vec<f64>`) on the cold path; evaluating a frequency against a parsed `ScalaScale` (`&self`) performs zero heap allocations on the hot path.
* **Line & Comment Rules:** Ignore empty/whitespace-only lines and comment lines beginning with `!` (after optional leading whitespace). Strip inline `!` comments and trailing descriptions when extracting tokens.
* **Header & Count:**
  1. First non-comment line: scale description string (trimmed, may be empty after comment stripping).
  2. Second non-comment line: integer note count $N \ge 1$ (`usize`).
  3. Next $N$ non-comment lines: pitch entries. Extra non-comment lines after $N$ or fewer than $N$ entries return `TruePitchError::ScalaParseError`.
* **Token & Ordering Rules:**
  * Token containing `.`: parsed as a finite positive `f64` cents value $c$, converted to ratio $r = 2^{c / 1200}$.
  * Token containing `/`: parsed as positive integers $p / q$ (single `/`, $p > 0$, $q > 0$, $p > q$), ratio $r = p / q$.
  * Plain integer token (no `.` or `/`): parsed as integer $n > 1$, ratio $r = n / 1$.
  * Every ratio must be finite, strictly greater than `1.0`, and strictly ascending (`ratio > prev_ratio`).
* **Period Folding & Matching:** The final ratio defines the scale's period (`period_ratio`). `evaluate(freq_hz, root_hz)` validates finite positive inputs, folds $\log_2$ pitch distance in cents across `period_ratio`, finds the nearest scale degree (including octave wrap to degree `0`), and returns `ScaleMatch { degree, target_hz, cents_offset }`.

### 2.5 Spectral Peak and $f_0$ Seed Estimation
1. **Window & FFT:** Apply a symmetric Hann window to the `frame_size` input samples and compute the real-to-complex FFT magnitude spectrum ($\Delta f_{\text{bin}} = f_s / N_{\text{frame}}$).
2. **Coarse $f_0$ Seed (HPS):** Compute the Harmonic Product Spectrum over downsampled factors $r \in \{1, 2, 3, 4\}$ within `[min_freq_hz, max_freq_hz]`, pick the peak bin, and refine with 3-point parabolic interpolation on log-magnitudes to obtain $f_{0,\text{seed}}$.
3. **Partial Tracking ($n = 1 \dots N$):** For partials up to `max_partials` below Nyquist, search near $n \cdot f_{0,\text{seed}}$ (within $\pm 3\%$ or at least $\pm 2$ FFT bins) for local spectral peaks above `noise_floor_db` and refine each peak with 3-point parabolic interpolation.

---

## 3. Core Types & Public Contracts (`crates/truepitch-core`)

### 3.1 Dependencies
* `truepitch-core` keeps `#![forbid(unsafe_code)]` and avoids heavy error-derivation crates, implementing `std::fmt::Display` and `std::error::Error` directly on `TruePitchError`.
* **TP-01–TP-03:** Zero external runtime dependencies in `truepitch-core`.
* **TP-04+:** `rustfft` is introduced for FFT execution with plans and scratch/work buffers pre-allocated outside the hot per-frame loop so frame processing allocates zero heap memory.

### 3.2 Locked Types (TP-02 & TP-03)
* **`TruePitchError` (`#[non_exhaustive]`):** Concrete error enum covering configuration errors (`InvalidConfig`), input/frame/SNR/partial/inharmonicity errors (`NonFiniteInput`, `FrameLengthMismatch`, `SignalBelowNoiseFloor`, `InsufficientPartials`, `UnphysicalInharmonicity`), and Scala errors (`ScalaParseError`).
* **`AnalyzerConfig`:** `Copy` struct with `pub` fields (`sample_rate_hz`, `frame_size`, `min_freq_hz`, `max_freq_hz`, `max_partials`, `noise_floor_db`), `Default`, and `validate(&self) -> Result<(), TruePitchError>` enforcing hard physical/domain bounds:
  * `sample_rate_hz`: finite in `[8000.0, 192000.0]`
  * `frame_size`: power of two in `[256, 16384]`
  * `min_freq_hz`: finite and `> 0.0`
  * `max_freq_hz`: finite, `> min_freq_hz`, and `< 0.5 * sample_rate_hz`
  * `max_partials`: in `[3, 16]`
  * `noise_floor_db`: finite and `< 0.0`
  * Sub-bin and near-Nyquist signal behavior is handled in DSP stages rather than config validation.
* **`ScalaScale` & `ScaleMatch`:** `ScalaScale::parse(&str) -> Result<ScalaScale, TruePitchError>`, `description(&self) -> &str`, `num_notes(&self) -> usize`, `period_ratio(&self) -> f64`, and `evaluate(&self, freq_hz: f64, root_hz: f64) -> Result<ScaleMatch, TruePitchError>` returning `ScaleMatch { degree, target_hz, cents_offset }`.

---

## 4. Quality Gates & Verification

Every milestone commit across `truepitch-core` and `truepitch-wasm` must pass all three checks without warnings or panics:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check -p truepitch-wasm --target wasm32-unknown-unknown

---

## 5. Hot-Path DSP Pipeline (`TP-04`)

### 5.1 Types & Ownership
- `PartialPeak`: `harmonic_number: usize` (1-based), `frequency_hz: f64`, `amplitude: f64`.
- `FrameAnalysis`: `rms_db: f64`, `f0_seed_hz: f64`, `partial_count: usize`.
- `DspAnalyzer`: holds `AnalyzerConfig`, `Arc<dyn Fft<f64>>`, `df_hz: f64`, `coherent_norm: f64`, and pre-allocated buffers (`window`, `fft_buffer`, `fft_scratch`, `magnitude_spectrum`, `hps_scores`).
- `DspAnalyzer::new(config: AnalyzerConfig) -> Result<Self, TruePitchError>` validates `config`, plans the forward `f64` FFT once, computes the periodic Hann window and normalization constant, and pre-allocates all scratch/spectral buffers.
- `DspAnalyzer::extract_partials(&mut self, samples: &[f64], partials_out: &mut [PartialPeak]) -> Result<FrameAnalysis, TruePitchError>` performs **zero heap allocations** and uses no `unsafe`, `unwrap`/`expect`/`panic!`, or unchecked slice indexing.

### 5.2 Deterministic Validation & Execution Order
1. **Slice lengths:** Return `Err(TruePitchError::FrameLengthMismatch)` if `samples.len() != config.frame_size` or `partials_out.len() < config.max_partials`.
2. **Finiteness, RMS & windowing:** Single pass checks `sample.is_finite()` (else `Err(TruePitchError::NonFiniteInput)`), accumulates sum of squares, and writes `Complex::new(sample * w[n], 0.0)` into `fft_buffer`. Computes `rms = (sum_sq / n_f64).sqrt()`; rejects non-positive/non-finite `rms` or `20.0 * rms.log10() < config.noise_floor_db` with `Err(TruePitchError::SignalBelowNoiseFloor)`.
3. **FFT & magnitude spectrum:** Runs `fft.process_with_scratch(&mut fft_buffer, &mut fft_scratch)` and fills `magnitude_spectrum[0..=N/2]` scaled by `coherent_norm` (`0.5 * coherent_norm` on DC and Nyquist bins). Rejects non-finite magnitudes with `Err(TruePitchError::NonFiniteInput)`.
4. **Log-HPS $f_0$ seed:** Evaluates candidate fundamental bins in `[ceil(min_freq_hz / df), floor(max_freq_hz / df)]` clamped to `[1, N/2 - 1]`. Uses up to `h_cap = config.max_partials.min(6)` harmonics with `H_k = min(h_cap, ((N/2 - 1) / k))` (requiring `H_k >= 2`) and length-normalized log score `(1 / H_k) * sum_{h=1..=H_k} ln(mag[h * k] + 1e-12)`. Refines best bin with 3-point parabolic interpolation (`delta` clamped to `[-0.5, 0.5]`) and checks `f0_seed_hz` lies within `[config.min_freq_hz, config.max_freq_hz]`; otherwise returns `Err(TruePitchError::InsufficientPartials)`.
5. **Partial peak extraction:** Computes mean interior magnitude `mean_mag` and sets `peak_threshold = (2.0 * mean_mag).max(f64::MIN_POSITIVE)`. For each harmonic `h` in `1..=config.max_partials` with `h * f0_seed_hz < 0.5 * sample_rate_hz - df_hz`, searches `[k_start, k_end]` with half-width `max(2, round(0.03 * f_pred / df_hz))` for strict local maxima (`mag[k] >= mag[k - 1]` and `mag[k] >= mag[k + 1]`) meeting `peak_threshold`. Refines each matched peak with 3-point parabolic interpolation (falling back to `delta = 0.0` unless concave-down `alpha - 2.0 * beta + gamma < -1e-15 * beta`). Requires `partial_count >= 3` (else `Err(TruePitchError::InsufficientPartials)`).

---

# --------------------------------------------------------------

## Locked Specifications (TP-01 – TP-03)

### TP-01: Workspace & Governance Baseline
* **Crate Topology:** Cargo workspace containing `truepitch-core` and `truepitch-wasm`.
* **Safety & Lint Gates:** `#![forbid(unsafe_code)]` across library code; workspace Clippy lints denying panics, `unwrap`, `expect`, indexing/slicing hazards, and numeric cast/precision footguns.
* **Verification Gate:** Every ticket must pass `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo check -p truepitch-wasm --target wasm32-unknown-unknown`.

### TP-02: Configuration & Error Contract (`AnalyzerConfig`, `TruePitchError`)
* **`AnalyzerConfig`:** Plain `Copy` struct with `pub` fields (`sample_rate_hz`, `frame_size`, `min_freq_hz`, `max_freq_hz`, `max_partials`, `noise_floor_db`) and `Default`.
* **Validation Scope (`validate(&self)`):** Enforces hard mathematical and physical domain bounds only—rejecting non-finite values, `sample_rate_hz` outside `[8000.0, 192000.0]`, `frame_size` not a power of two in `[256, 16384]`, `min_freq_hz <= 0.0`, `max_freq_hz <= min_freq_hz` or `>= 0.5 * sample_rate_hz`, `max_partials` outside `[3, 16]`, and `noise_floor_db >= 0.0`. Sub-bin and near-Nyquist DSP heuristics are deferred to signal-processing stages rather than config validation.
* **`TruePitchError`:** `#[non_exhaustive]` error enum implementing `std::fmt::Display` and `std::error::Error` with zero external error-macro dependencies.

### TP-03: Scala Scale Parsing & Pitch Evaluation (`ScalaScale`, `ScaleMatch`)
* **Cold vs. Hot Allocation Split:** `.scl` parsing allocates `Vec<f64>` ratios on the cold path; `ScalaScale::evaluate(&self, freq_hz, root_hz)` performs zero heap allocations on the hot path.
* **`.scl` Grammar & Invariants:** Skips blank lines and `!` comment lines; reads trimmed description, declared note count `N >= 1`, and exact `N` pitch entries (rejecting missing, extra, or non-ascending entries). Supports cents tokens (containing `.`, converted via `2^(cents/1200)`), fractional ratios (`num/den`), and bare integer ratios (`n` -> `n/1`), enforcing strictly ascending ratios above `1.0`.
* **Cents-Space Period Folding:** `evaluate` validates positive finite `freq_hz` and `root_hz`, folds `log2` pitch distance in cents across the scale's period (`period_ratio`), snaps to the nearest scale degree (including octave wrap to degree `0`), and returns `ScaleMatch { degree, target_hz, cents_offset }`.

## Locked Specifications

### TP-04 — Frame Partial Extraction & Log-Magnitude HPS Seeding
- **Signal & Windowing:** Accepts caller-owned PCM sample slices (`&[f64]`) matching `AnalyzerConfig::frame_size` and `sample_rate_hz`, applying a pre-allocated Hann window and forward FFT (`rustfft`) with zero heap allocations on the analysis path.
- **Seed Estimation (`f0_seed_hz`):** Estimates an initial fundamental frequency seed via log-magnitude Harmonic Product Spectrum (HPS) across harmonics `1..=H` (`H = min(max_partials, max_harmonics)`) within `[min_freq_hz, max_freq_hz]`, with three-point parabolic peak interpolation around the winning bin.
- **Partial Extraction (`PartialPeak`):** Searches around each expected harmonic multiple `h * f0_seed_hz` above `noise_floor_db`, refines peak frequencies via three-point parabolic interpolation, writes up to `partials_out.len()` peaks without heap allocation, and returns `FrameAnalysis { rms_db, f0_seed_hz, partial_count }`.
- **Error Handling:** Returns `TruePitchError` variants (such as invalid configuration, frame length mismatch, non-finite input, or `InsufficientPartials`) rather than panicking or allocating on error paths.

### TP-05 — String Inharmonicity `B` & Refined `f0` Estimation
- **Physical Model:** Models stretched-string partial frequencies as $f_h = h \cdot f_0 \sqrt{1 + B h^2}$, linearized via $x_i = h_i^2$ and $y_i = (f_{h_i} / h_i)^2$ so that $y = f_0^2 + (f_0^2 B) x$.
- **Estimator (`estimate_inharmonicity`):** Operates on `&[PartialPeak]` in $O(n)$ time and $O(1)$ stack space with zero heap allocations using two-pass centered weighted least squares weighted by $w_i = \text{amplitude}_i^2$.
- **Validation & Bounds:**
  - Rejects non-finite frequencies/amplitudes with `TruePitchError::NonFiniteInput`.
  - Requires at least `3` distinct positive-amplitude harmonics (`harmonic_number >= 1`, `frequency_hz > 0.0`, `amplitude > 0.0`) and non-degenerate variance; otherwise returns `TruePitchError::InsufficientPartials`.
  - Clamps minor negative estimation jitter in `[-1e-4, 0.0)` to `0.0`, rejects values outside `[-1e-4, 0.05]` with `TruePitchError::UnphysicalInharmonicity { b }`, and returns `InharmonicityEstimate { f0_hz, inharmonicity_b, partials_used }`.
- **Combined Frame Entry Point:** `DspAnalyzer::analyze_frame` runs partial extraction and inharmonicity/refined-`f0` estimation over caller-owned buffers with zero heap allocations.

### TP-06 — Unified Tuner Pitch Evaluation (`ScalaScale`) *(Draft — Lock After Inspecting `ScalaScale`)*
- **Inputs:** Takes refined pitch/inharmonicity output (`InharmonicityEstimate`), a borrowed `&ScalaScale`, and a positive finite `reference_hz` anchor.
- **Pitch Mapping:** Evaluates `estimate.f0_hz` against scale degrees generated relative to `reference_hz`, selecting the closest scale degree and computing signed deviation in cents (`1200.0 * (f0_hz / target_hz).log2()`).
- **Output & Constraints:** Returns a `Copy` tuning evaluation struct with zero heap allocations and explicit `TruePitchError` checks for non-finite or non-positive frequencies/parameters.
