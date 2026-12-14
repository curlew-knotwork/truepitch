# SPEC.md — TruePitch v1.0 Specification

## 1. Purpose & v1.0 Scope
TruePitch is a local-first acoustic string-inharmonicity analyzer and microtonal temperament tuner built in Rust and WebAssembly.

### In Scope (v1.0)
- **Fundamental frequency ($f_0$) estimation** for monophonic plucked/struck acoustic strings (guitar, mandolin, piano, bouzouki, harp) from mono `f32` PCM frames.
- **Harmonic partial peak extraction** ($n = 1 \dots N$) and **inharmonicity coefficient ($B$) estimation** via weighted linear regression of $f_n / n$ against $n^2$.
- **Scala `.scl` temperament parsing & pitch-target evaluation**, comparing measured $f_0$ and partials against both pure harmonic ratios and inharmonic stretched targets.
- **Zero-allocation real-time frame analysis** in `truepitch-core`, exposed via `truepitch-wasm` to an offline-first PWA (`AudioWorklet` + visual partial/cents display).

### Explicit Non-Goals (Out of Scope for v1.0)
- Polyphonic chord transcription or multi-instrument source separation.
- Audio file decoding/encoding (WAV/MP3/FLAC I/O stays out of `truepitch-core`).
- Scala `.kbm` keyboard mapping files (v1.0 maps scale degrees relative to a configurable reference note frequency `ref_hz`).
- Cloud sync, user accounts, telemetry, or network requests.
- Real-time audio synthesis / playback engine.

---

## 2. Physics & Mathematical Definitions

### 2.1 Stiff-String Inharmonicity Model
Partial frequencies $f_n$ (in $\text{Hz}$) of a stiff string follow the Fletcher-Rossing equation:
$$f_n = n \cdot f_0 \sqrt{1 + B n^2}$$
where:
- $n \in \{1, 2, \dots, N\}$ is the partial index ($n = 1$ is the fundamental).
- $f_0 > 0$ is the ideal zero-stiffness fundamental frequency in $\text{Hz}$.
- $B \ge 0$ is the dimensionless inharmonicity coefficient (typical range: $10^{-5}$ for thin guitar strings up to $10^{-2}$ for short bass piano strings).

### 2.2 Linearized Regression for $f_0$ and $B$
Squaring and dividing by $n^2$ yields a linear relation $y_n = a + b x_n$:
$$\left(\frac{f_n}{n}\right)^2 = f_0^2 + (f_0^2 B)\, n^2$$
with $x_n = n^2$, $y_n = (f_n / n)^2$, intercept $a = f_0^2$, and slope $b = f_0^2 B$:
- Require at least **3 valid detected partials** with SNR above threshold.
- Solve weighted least squares (weights = partial peak linear magnitude) to obtain $a$ and $b$.
- If $a \le 0$ or $b < 0$ (clamped to $B = 0.0$ when within numerical noise $-10^{-9} \le b < 0$, rejected if $b < -10^{-9}$), return `AnalysisError::UnphysicalInharmonicity`.
- Recover $f_0 = \sqrt{a}$ and $B = b / a$.

### 2.3 Cents Deviation
For measured frequency $f_{\text{meas}} > 0$ and target frequency $f_{\text{target}} > 0$:
$$\Delta c = 1200 \cdot \log_2\left(\frac{f_{\text{meas}}}{f_{\text{target}}}\right)$$

### 2.4 Scala `.scl` Parsing Rules
- Ignore blank lines and comment lines beginning with `!` (after optional leading ASCII whitespace).
- First non-comment line: scale description string (may be empty).
- Second non-comment line: integer note count $K$ ($1 \le K \le 128$).
- Next $K$ non-comment lines: pitch values per degree (inline `!` comments stripped):
  - **Ratio (`p/q` or integer `p`):** positive integers $p > 0, q > 0$; ratio $r = p / q$.
  - **Cents (contains `.`):** finite `f64` value $c$; ratio $r = 2^{c / 1200}$.
  - Reject negative values, zero denominators, `NaN`/`Inf`, or fewer than $K$ pitch lines with `ScalaError`.
- The $K$-th entry defines the period ratio (typically `2/1` = octave).

### 2.5 Spectral Peak and Fundamental (`f0`) Estimation

1. **Window and FFT:** Apply a symmetric Hann window to the `frame_size` input samples and compute the real-to-complex FFT magnitude spectrum (`bin_hz = sample_rate_hz / frame_size`).
2. **Coarse `f0` Seed (HPS):** Compute the Harmonic Product Spectrum over downsampled factors `r` in `{1, 2, 3, 4}` within `[min_freq_hz, max_freq_hz]`. Select the bin maximizing the product, then refine with 3-point parabolic interpolation on log-magnitudes to obtain `f0_seed`.
3. **Partial Tracking (`n = 1 .. N`):** For each partial `n` (while `n * f0_seed < Nyquist` and `n <= max_partials`), search within `+/- 3%` (or at least `+/- 2` FFT bins) of `n * f0_seed` for the strongest local spectral peak above `noise_floor_db`, and refine its frequency via 3-point parabolic interpolation.

---

## 3. Core Types & Public Signatures (`crates/truepitch-core`)

### 3.1 Approved Dependencies (`truepitch-core`)
- `rustfft = "6"` (real/complex FFT planning; plans allocated once inside `ScratchBuffer::new`, zero allocations during `process_frame`).
- No other runtime dependencies in `truepitch-core`. (`thiserror` omitted—hand-write clean `Display` + `std::error::Error` impls to keep dependency count at 1).

### 3.2 Data Structures & Errors
```rust
#![forbid(unsafe_code)]

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalyzerConfig {
    pub sample_rate_hz: f64,   // Valid: 8_000.0..=192_000.0
    pub frame_size: usize,     // Valid: power of two in 1024..=16384
    pub min_freq_hz: f64,      // Default: 50.0 (must be > 0.0 and < max_freq_hz)
    pub max_freq_hz: f64,      // Default: 2000.0 (must be < sample_rate_hz / 2.0)
    pub max_partials: usize,   // Default: 8 (valid: 3..=16)
    pub noise_floor_db: f64,   // Default: -60.0 (must be finite and < 0.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Partial {
    pub index: usize,          // 1-based partial number n
    pub freq_hz: f64,          // Parabolic-interpolated peak frequency
    pub magnitude_db: f64,     // Peak magnitude in dBFS
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameAnalysis {
    pub fundamental_hz: f64,   // Ideal f0 from inharmonicity fit
    pub inharmonicity_b: f64,  // Dimensionless stiffness coefficient B >= 0.0
    pub partials_used: usize,  // Count of partials included in regression (>= 3)
    pub rms_db: f64,           // Frame RMS level in dBFS
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScalaScale {
    pub description: String,
    pub ratios: Vec<f64>,      // Length K; ratios[K - 1] is period ratio
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TuningMatch {
    pub degree: usize,         // 0-based scale degree index
    pub octave_offset: i32,    // Period shifts from reference pitch
    pub target_hz: f64,        // Target frequency in Hz
    pub cents_off: f64,        // Measured minus target in cents
}

#[derive(Debug, Clone, PartialEq)]
pub enum TruePitchError {
    InvalidConfig(&'static str),
    FrameLengthMismatch { expected: usize, actual: usize },
    NonFiniteInput,
    SignalBelowNoiseFloor { rms_db: f64, floor_db: f64 },
    NoPitchDetected,
    InsufficientPartials { found: usize, required: usize },
    UnphysicalInharmonicity { slope: f64, intercept: f64 },
    ScalaParseError { line: usize, reason: &'static str },
}


## Locked Specifications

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
