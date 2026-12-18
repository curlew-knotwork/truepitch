# SPEC.md — TruePitch v1.0 Specification

## 1. Purpose & v1.0 Scope

TruePitch is a local-first acoustic string-inharmonicity analyzer and microtonal temperament tuner built in Rust and WebAssembly (`truepitch-core` and `truepitch-wasm`).

### In Scope (v1.0)
* Fundamental frequency ($f_0$) estimation for monophonic plucked or struck acoustic strings (guitar, mandolin, piano, bouzouki, harp) from mono `f64` PCM frames. The browser delivers `f32` samples; the worklet widens them to `f64` when it copies them into its ring buffer.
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
* Require at least 3 usable partials with distinct harmonic numbers; fewer returns `InsufficientPartials`. A partial is usable when its harmonic number is at least 1 and its frequency and amplitude are positive. A non-finite frequency or amplitude returns `NonFiniteInput`.
* Solve weighted linear least squares (weights = squared partial peak amplitude) to obtain intercept $a$ and slope $b$. The fit makes two centred passes over the partials, in $O(n)$ time and $O(1)$ stack space, with no heap allocation.
* If $a \le 0$, return `UnphysicalInharmonicity { b: NaN }`: there is no meaningful $B$ to report.
* Recover $f_0 = \sqrt{a}$ and $B = b / a$.
* If $B$ is outside $[-10^{-4},\ 0.05]$, return `UnphysicalInharmonicity { b }` with the fitted $B$.
* If $-10^{-4} \le B < 0$, clamp $B$ to `0.0` (numerical jitter around zero stiffness).
* **Fit quality.** A line can be drawn through any three peaks, so the fit also measures how far the partials miss it: $r = \sqrt{\mathrm{SSR} / \sum w}\ /\ \bar y$, the weighted RMS distance of the points from the line over the weighted mean of $y$. It is dimensionless. If $r > 0.008$, return `TruePitchError::PoorFit { residual: r }`. This check runs last, so a frame with an unphysical $B$ is reported as `UnphysicalInharmonicity`, not `PoorFit`. Section 4.2 gives the measurements behind 0.008.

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
* **Period Folding & Matching:** The final ratio defines the scale's period (`period_ratio`). It is degree `0` of the next period, not a degree of its own, so `degree < num_notes` always holds. `evaluate(freq_hz, root_hz)` returns `InvalidArgument` unless both inputs are finite and positive. It folds $\log_2$ pitch distance in cents across `period_ratio`, finds the nearest of the root, the first $N-1$ ratios and the next period's root, and returns `ScaleMatch { degree, target_hz, cents_offset }`. A pitch a few cents flat of the period is therefore degree `0` with a negative offset, never degree $N$.

### 2.5 Spectral Peak and $f_0$ Seed Estimation
1. **Window & FFT:** Apply a periodic Hann window to the `frame_size` input samples and compute the real-to-complex FFT magnitude spectrum ($\Delta f_{\text{bin}} = f_s / N_{\text{frame}}$).
2. **Coarse $f_0$ Seed (HPS):** For every candidate fundamental bin $k$ in `[min_freq_hz, max_freq_hz]`, score the spectrum at its harmonics $k, 2k, \dots, H_k k$ (at most `min(max_partials, 6)` of them, and at least 2) with a $1/h$-weighted mean of log-magnitudes, so lower harmonics count more. Pick the best bin and refine it with 3-point parabolic interpolation on the **linear** magnitudes to obtain $f_{0,\text{seed}}$.
3. **Alias Guard:** When the fundamental is weak, the HPS vote can land on an alias: an octave ($2\times$, $4\times$) or a fifth ($1.5\times$, $3\times$) above the true $f_0$. For each divisor $d \in \{2, 1.5, 3, 4\}$, in that order, the candidate $f_{0,\text{seed}} / d$ (skipped below `min_freq_hz`) is scored by the partial peaks found at its multiples, using the peak search of item 4. The first candidate that meets all four conditions replaces the seed: (a) it finds at least 3 peaks; (b) at least 2 of them lie more than $0.08 \cdot f_{0,\text{seed}}$ from an integer multiple of the current seed; (c) it finds at most one peak fewer than the current seed; (d) its off-multiple peaks carry at least 15% of the current seed's total peak amplitude. The replacement value is the frequency of the strongest peak among the candidate's harmonics 1 to 3, divided by that harmonic number; if that is below `min_freq_hz` or no such peak exists, the candidate $f_{0,\text{seed}} / d$ itself is used. At most two replacements are made per frame, which covers $4\times$ as $2\times$ of $2\times$. There is no frequency limit.
4. **Partial Tracking ($n = 1 \dots N$):** For partials up to `max_partials` below Nyquist, search near $n \cdot f_{0,\text{seed}}$ (within $\pm 3\%$ or at least $\pm 2$ FFT bins) for local spectral peaks above `noise_floor_db` and refine each peak with 3-point parabolic interpolation.

---

## 3. Core Types & Public Contracts (`crates/truepitch-core`)

### 3.1 Layout and Dependencies
* `truepitch-core` is split by job: `error.rs` (`TruePitchError`), `config.rs` (`AnalyzerConfig`), `scala.rs` (`ScalaScale`, `ScaleMatch`) and `dsp.rs` with `dsp/` (the analysis pipeline: `analyzer`, `spectrum`, `seed`, `partials`, `fit`, `tuner`, `types` and `numeric`; the module doc in `dsp.rs` lists them as stages). `lib.rs` re-exports the public names, so callers import everything from the crate root.
* `truepitch-core` keeps `#![forbid(unsafe_code)]` and avoids heavy error-derivation crates, implementing `std::fmt::Display` and `std::error::Error` directly on `TruePitchError`.
* The only runtime dependency of `truepitch-core` is `rustfft` (default features off), used for the FFT. Its plan and scratch buffers are created in `DspAnalyzer::new`, outside the per-frame path, so frame processing allocates nothing.

### 3.2 Public Types
* **`TruePitchError` (`#[non_exhaustive]`):** Concrete error enum. `InvalidConfig(&'static str)` is a bad `AnalyzerConfig` field; `InvalidArgument(&'static str)` is a bad function argument, such as a non-positive `root_hz`. The per-frame errors are `NonFiniteInput`, `FrameLengthMismatch { expected, actual }`, `SignalBelowNoiseFloor { rms_db, floor_db }`, `InsufficientPartials { found, required }`, `UnphysicalInharmonicity { b }` and `PoorFit { residual }` (real peaks that do not lie on one string's curve: noise, hum, or two strings at once). `ScalaParseError(&'static str)` is malformed `.scl` text. No variant owns heap data, so building one never allocates.
* **`AnalyzerConfig`:** `Copy` struct with `pub` fields (`sample_rate_hz`, `frame_size`, `min_freq_hz`, `max_freq_hz`, `max_partials`, `noise_floor_db`), `Default`, and `validate(&self) -> Result<(), TruePitchError>` enforcing hard physical/domain bounds:
  * `sample_rate_hz`: finite in `[8000.0, 192000.0]`
  * `frame_size`: power of two in `[256, 16384]`
  * `min_freq_hz`: finite and `> 0.0`
  * `max_freq_hz`: finite, `> min_freq_hz`, and `< 0.5 * sample_rate_hz`
  * `max_partials`: in `[3, 16]`
  * `noise_floor_db`: finite and `< 0.0`
  * Sub-bin and near-Nyquist signal behavior is handled in DSP stages rather than config validation.
* **`ScalaScale` & `ScaleMatch`:** `ScalaScale::parse(&str) -> Result<ScalaScale, TruePitchError>`, `description(&self) -> &str`, `num_notes(&self) -> usize`, `period_ratio(&self) -> f64`, and `evaluate(&self, freq_hz: f64, root_hz: f64) -> Result<ScaleMatch, TruePitchError>` returning `ScaleMatch { degree, target_hz, cents_offset }`. `parse` fails with `ScalaParseError`; `evaluate` fails with `InvalidArgument` (section 2.4).

---

## 4. Quality Gates & Verification

Every milestone commit across `truepitch-core` and `truepitch-wasm` must pass all three checks without warnings or panics:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check -p truepitch-wasm --target wasm32-unknown-unknown
```

The wasm boundary is also tested from JavaScript with `make test-web` (Node 20+ and `wasm-bindgen`; see section 6). It is not one of the three gates.

### 4.1 Measured Accuracy

Measured on clean (noiseless) synthetic stiff strings: 7 notes from 82.41 Hz to 440 Hz, $B \in \{0,\ 3 \times 10^{-4},\ 10^{-3}\}$, 8 partials of decreasing amplitude, `min_freq_hz = 28.0`, `max_freq_hz = 1500.0`, `max_partials = 8`. The figures are identical at `min_freq_hz = 40.0`: the lower limit changes nothing for these notes. Error is $|1200 \log_2(\hat f_0 / f_0)|$ for the `f0_hz` returned by `analyze_frame`. That is 21 frames per row. Worst and mean cover the frames that returned a result.

| Sample rate | Frame size | Bin spacing | Worst error | Mean error | Frames that returned an error |
|---|---|---|---|---|---|
| 44100 Hz | 16384 | 2.69 Hz | 1.21 cents | 0.55 cents | 0 of 21 |
| 48000 Hz | 16384 | 2.93 Hz | 1.75 cents | 0.61 cents | 0 of 21 |
| 44100 Hz | 8192 | 5.38 Hz | 2.48 cents | 1.14 cents | 0 of 21 |
| 48000 Hz | 8192 | 5.86 Hz | 3.36 cents | 1.25 cents | 1 of 21 |
| 44100 Hz | 4096 | 10.77 Hz | 4.99 cents | 2.39 cents | 2 of 21 |
| 48000 Hz | 4096 | 11.72 Hz | 3.26 cents | 1.82 cents | 1 of 21 |

`crates/truepitch-core/tests/accuracy.rs` guards the 16384-sample rows. Smaller frames are less accurate and sometimes return an error, which is why the web app uses 16384.

A synthetic 5-string bass low B (30.87 Hz) is read within 1.6 cents at 44.1 and 48 kHz, with a strong or a rolled-off fundamental, with `min_freq_hz = 28.0`. With `min_freq_hz = 40.0` the same note is read about 61.7 Hz, an octave high, with no error. `crates/truepitch-core/tests/low_string.rs` pins both. A note a little below `min_freq_hz` is not rejected; it reads as an overtone.

A 55 Hz string at 48 kHz with `B` of 0 or 1e-5 returns `UnphysicalInharmonicity` (fitted `B` about -1.5e-4, just past the -1e-4 tolerance), and with `B` of 2e-4 reads about 3 cents off. This is independent of `min_freq_hz` and is open as part of TP-12.

Not measured: pure tones and real instrument recordings (apart from the one low-E file). Noise is measured in section 4.2. The 0.15-cent figure in the TP-05 ticket (`BACKLOG.md`) was not met and has no test, and the stiff-string results above are looser than that.

### 4.2 Fit-quality check (`PoorFit`)

Why it exists: before it, about half of all noise-only frames gave a confident reading, because the stiffness fit draws a line through any three peaks. The check is the residual $r$ of section 2.2, refused above `MAX_FIT_RESIDUAL = 0.008` (`crates/truepitch-core/src/dsp/fit.rs`).

**How the limit was chosen.** About 6,400 synthetic frames at 48 kHz, 16384 samples, 8 partials, 28 to 1500 Hz: clean strings (11 notes from 30.9 to 659 Hz, three stiffnesses, strong and rolled-off fundamentals), the same strings in white, pink and brown noise from 40 dB down to 0 dB signal-to-noise, decaying plucks with and without room noise, and 3,300 frames of noise alone. The measure was computed outside the crate, from the partials it returns. A "correct" reading is within 20 cents of the true pitch.

| Limit | Noise-only frames that still read | Correct readings kept | Wrong string readings kept |
|---|---|---|---|
| none (before) | 54% | 100% | 100% |
| 0.002 | 0.06% | 93.4% | 0% |
| 0.004 | 0.33% | 99.1% | 0% |
| 0.006 | 0.48% | 99.4% | 3.4% |
| **0.008** | **0.64%** | **99.8%** | **5.2%** |
| 0.010 | 0.91% | 99.9% | 10.3% |

On the one real recording (`test.wav`, a low guitar E at 24 kHz) 99.4% of the on-pitch readings are kept at 0.004, and 99.8% at 0.008.

**Why 0.008 and not 0.004.** 0.004 was the first choice. A second, larger run (both sample rates, three frame sizes, 12,960 frames; the output before and after was compared line by line) showed it refusing clean notes: a 41.2 Hz string at 44.1 kHz scored up to 0.0042, and a clean 110 Hz string in a 4096-sample frame scored 0.0059. 0.008 leaves about twice that margin. At the app's settings and realistic stiffness (B up to 0.001), none of 1,074 correct readings is refused at 0.008.

**What it does not fix.**
- 0.64% of noise-only frames still read, and 5% of wrong string readings survive.
- At $B = 0.01$ (short piano bass strings, outside the stated guitar and bass range) the check refuses most readings. The old code was already wrong on 186 of 234 of those by more than 20 cents, and most of the rest were only just within 20 cents. This is open as part of TP-12.
- The noise is synthetic (white, pink, brown). Real rooms, with speech, hum and clatter, are not measured, and the single real recording is the only real data.
- Two strings at once are refused only some of the time. A chord is not a supported case.
- **Two synthetic signal sets disagreed, and the cause is not known.** A noiseless 41.2 Hz note scored at most 0.0016 in the first set and up to 0.0042 in the second, which built its signals differently (starting phase and amplitude pattern are the likely differences). Nothing here depends on which is right, but it is why the limit has a margin and not a tight fit.

**To re-measure** (after changing the analysis, or if real recordings disagree): generate clean strings, strings plus noise, and noise alone; run each frame through `analyze_frame` with the check disabled (set the limit to infinity); compute $r$ from the returned partials and estimate; and count, per limit, the noise frames that read, the correct readings kept and the wrong readings kept. Change the constant only if the table above changes.

`crates/truepitch-core/tests/poor_fit.rs` pins the behaviour from outside: 400 fixed-seed noise frames must read less than 3% of the time, refused frames must report `PoorFit`, and a clean string with light noise must still be read.

---

## 5. Hot-Path DSP Pipeline

### 5.1 Types & Ownership
- `PartialPeak`: `harmonic_number: usize` (1-based), `frequency_hz: f64`, `amplitude: f64`.
- `FrameAnalysis`: `rms_db: f64`, `f0_seed_hz: f64`, `partial_count: usize`.
- `DspAnalyzer`: holds `AnalyzerConfig`, `Arc<dyn Fft<f64>>`, `df_hz: f64`, `coherent_norm: f64`, and pre-allocated buffers (`window`, `fft_buffer`, `fft_scratch`, `magnitude_spectrum`).
- `DspAnalyzer::new(config: AnalyzerConfig) -> Result<Self, TruePitchError>` validates `config`, plans the forward `f64` FFT once, computes the periodic Hann window and normalization constant, and pre-allocates all scratch/spectral buffers.
- `DspAnalyzer::extract_partials(&mut self, samples: &[f64], partials_out: &mut [PartialPeak]) -> Result<FrameAnalysis, TruePitchError>` performs **zero heap allocations** and uses no `unsafe`, `unwrap`/`expect`/`panic!`, or unchecked slice indexing.
- `crates/truepitch-core/tests/zero_alloc.rs` checks this by counting allocator calls around `analyze_frame`, `analyze_and_tune` and `ScalaScale::evaluate`, including the error path of `evaluate`. The counting allocator needs `unsafe`, which is why it lives in an integration test and not in the crate.

### 5.2 Deterministic Validation & Execution Order
1. **Slice lengths:** Return `Err(TruePitchError::FrameLengthMismatch)` if `samples.len() != config.frame_size` or `partials_out.len() < config.max_partials`.
2. **Finiteness, RMS & windowing:** Single pass checks `sample.is_finite()` (else `Err(TruePitchError::NonFiniteInput)`), accumulates sum of squares, and writes `Complex::new(sample * w[n], 0.0)` into `fft_buffer`. Computes `rms = (sum_sq / n_f64).sqrt()`; rejects non-positive/non-finite `rms` or `20.0 * rms.log10() < config.noise_floor_db` with `Err(TruePitchError::SignalBelowNoiseFloor)`.
3. **FFT & magnitude spectrum:** Runs `fft.process_with_scratch(&mut fft_buffer, &mut fft_scratch)` and fills `magnitude_spectrum[0..=N/2]` scaled by `coherent_norm` (`0.5 * coherent_norm` on DC and Nyquist bins). Rejects non-finite magnitudes with `Err(TruePitchError::NonFiniteInput)`.
4. **Log-HPS $f_0$ seed:** Evaluates candidate fundamental bins in `[ceil(min_freq_hz / df), floor(max_freq_hz / df)]` clamped to `[1, N/2 - 1]`. Uses up to `h_cap = config.max_partials.min(6)` harmonics with `H_k = min(h_cap, ((N/2 - 1) / k))` (requiring `H_k >= 2`) and the `1/h`-weighted mean log score `sum_{h=1..=H_k} (1/h) * ln(mag[h * k] + 1e-6) / sum_{h=1..=H_k} (1/h)`. Refines best bin with 3-point parabolic interpolation on linear magnitudes (`delta` clamped to `[-0.5, 0.5]`) and checks `f0_seed_hz` lies within `[config.min_freq_hz, config.max_freq_hz]`; otherwise returns `Err(TruePitchError::InsufficientPartials)`.
   - **4a. Alias guard:** Applies section 2.5 item 3 to the seed, using the `peak_threshold` defined in step 5, before partials are extracted. Performs no heap allocation.
5. **Partial peak extraction:** Computes mean interior magnitude `mean_mag` and sets `peak_threshold = (2.0 * mean_mag).max(f64::MIN_POSITIVE)`. For each harmonic `h` in `1..=config.max_partials` with `h * f0_seed_hz < 0.5 * sample_rate_hz - df_hz`, searches `[k_start, k_end]` with half-width `max(2, round(0.03 * f_pred / df_hz))` for local maxima (`mag[k] >= mag[k - 1]` and `mag[k] >= mag[k + 1]`) meeting `peak_threshold`, keeping the strongest. Refines each matched peak with 3-point parabolic interpolation (falling back to `delta = 0.0` unless concave-down `alpha - 2.0 * beta + gamma < -1e-15 * beta`). Requires `partial_count >= 3` (else `Err(TruePitchError::InsufficientPartials)`).

### 5.3 Combined Entry Points
All of these allocate nothing and take caller-owned slices.
- `estimate_inharmonicity(&[PartialPeak]) -> Result<InharmonicityEstimate, TruePitchError>` runs the fit of section 2.2. `InharmonicityEstimate { f0_hz, inharmonicity_b, partials_used }` is `Copy`.
- `DspAnalyzer::analyze_frame(samples, partials_out) -> Result<(FrameAnalysis, InharmonicityEstimate), TruePitchError>` runs `extract_partials`, then `estimate_inharmonicity` on the partials it found.
- `evaluate_tuner(estimate, &scale, root_hz) -> Result<TunerReading, TruePitchError>` returns `NonFiniteInput` if `f0_hz` or `inharmonicity_b` is not finite, then calls `ScalaScale::evaluate(estimate.f0_hz, root_hz)`, which rejects a bad `root_hz` with `InvalidArgument`.
- `DspAnalyzer::analyze_and_tune(samples, partials_out, &scale, root_hz) -> Result<(FrameAnalysis, TunerReading), TruePitchError>` runs `analyze_frame` and then `evaluate_tuner`.
- `TunerReading { f0_hz, inharmonicity_b, partials_used, degree, target_hz, cents_offset }` is `Copy`.

---

## 6. WebAssembly Boundary (`crates/truepitch-wasm`)

`TruePitchSession` is plain Rust, so it is tested on the host without a browser. `new(config, scl_contents)` builds the `DspAnalyzer`, parses the scale and allocates the partials buffer once. `process_frame(samples, root_hz)` returns `(FrameAnalysis, TunerReading)` without allocating. A different scale or configuration needs a new session.

`WasmPitchSession` wraps it for JavaScript. It holds no DSP or scale math.

* **Constructor:** `new WasmPitchSession(sample_rate_hz, frame_size, min_freq_hz, max_freq_hz, max_partials, noise_floor_db, scl_contents)` throws for an invalid configuration or `.scl` text.
* **`process_frame(samples: Float64Array, root_hz) -> FrameOutcome`** returns one of:
  * `Reading`: a pitch was found. The getters `f0_hz`, `inharmonicity_b`, `target_hz`, `cents_offset`, `degree`, `partials_used` and `rms_db` hold it.
  * `Quiet`: the frame is below the noise floor (`SignalBelowNoiseFloor`). `rms_db` is updated and `partials_used` is `0`.
  * `Unstable`: there is sound but no usable pitch (`InsufficientPartials`, `UnphysicalInharmonicity` or `PoorFit`). `partials_used` is `0`.
* **Quiet and unstable frames are return values, not exceptions.** Decaying strings and silent rooms produce them constantly. Any other error (wrong frame length, non-finite samples, bad `root_hz`) throws the error's `Display` text, for example `invalid argument: root_hz must be finite and greater than 0.0`. That text is for people; JavaScript must not branch on it.
* **The getters keep the last reading** until the next `Reading` replaces it. Check the outcome before using them.
* The mapping from error to outcome is `FrameOutcome::from_error`. `web/test/boundary.test.mjs` drives the compiled wasm through these calls; run it with `make test-web`.
