# Architecture

## The shape

Three layers, and the rule is that maths lives only in the bottom one.

```
web/                  UI, microphone, AudioWorklet, service worker (plain JavaScript, no build step)
  |  Float64Array frames in, FrameOutcome + getters out
crates/truepitch-wasm thin wasm-bindgen wrapper: no DSP, no scale maths
  |
crates/truepitch-core pure Rust: FFT analysis, stiffness fit, Scala scales. No I/O, no unsafe.
```

`truepitch-core` depends only on `rustfft`. It never touches a browser, a file or an audio device, so everything in it can be tested on the host with synthetic signals.

## What happens to one frame

The browser delivers audio in small blocks. The worklet keeps a ring buffer and, every 2048 samples (about 43 ms at 48 kHz), copies out the latest 16384 samples (about 0.34 s). Each copy is one frame.

1. **Check the frame.** `DspAnalyzer::extract_partials` rejects a wrong length (`FrameLengthMismatch`), non-finite samples (`NonFiniteInput`) and a frame quieter than `noise_floor_db` (`SignalBelowNoiseFloor`).
2. **Window and FFT.** A periodic Hann window, then a real FFT through `rustfft`. The result is a magnitude spectrum with bin spacing `sample_rate / frame_size`.
3. **Rough pitch** (`dsp/seed.rs`). `estimate_f0_seed_hps` scores every candidate fundamental in `[min_freq_hz, max_freq_hz]` by the weighted log-magnitude at its multiples, and refines the best bin by parabolic interpolation.
4. **Alias guard** (also `seed.rs`). `disambiguate_f0_seed` asks whether the seed is really an octave or a fifth above the true pitch. It calls `gather_seed_evidence` on the candidates `seed/2`, `/1.5`, `/3` and `/4`, and switches only when all the conditions in [SPEC.md](../SPEC.md) section 2.5 hold. The thresholds are named constants at the top of `dsp.rs`.
5. **Find the partials** (`dsp/partials.rs`). For each harmonic `n` up to `max_partials`, `Spectrum::find_peak_near` (in `dsp/spectrum.rs`) looks within about 3% of `n × seed` for a spectral peak above a threshold and refines its frequency.
6. **Fit the stiffness curve** (`dsp/fit.rs`). `estimate_inharmonicity` fits `(f_n / n)² = f0² + f0²·B·n²` by weighted least squares, with weights of amplitude squared. The intercept gives `f0`, and the slope over the intercept gives `B`. It then measures how far the partials miss the line and refuses the frame as `PoorFit` above `MAX_FIT_RESIDUAL` (0.008), because a line can be drawn through any three peaks, noise included.
7. **Match to the scale.** `evaluate_tuner` calls `ScalaScale::evaluate`, which folds the pitch into one period, picks the nearest degree and reports the offset in cents.

`DspAnalyzer::analyze_and_tune` runs steps 1 to 7 in one call, and `analyze_frame` runs 1 to 6. At the wasm boundary, `WasmPitchSession::process_frame` wraps that and returns a `FrameOutcome`: `Reading`, `Quiet` or `Unstable`. See [SPEC.md](../SPEC.md) sections 5 and 6 for exact rules.

## Where things live

| Path | Job |
|---|---|
| `crates/truepitch-core/src/error.rs` | `TruePitchError`. Every variant is documented. None owns heap data. |
| `.../config.rs` | `AnalyzerConfig` and `validate`, the single gate for settings. |
| `.../scala.rs` | `.scl` parsing and `ScalaScale::evaluate`. |
| `.../dsp.rs` and `.../dsp/` | The analysis pipeline, one file per job. `dsp.rs` is a short map: the stages as a table, then the module list. `dsp/analyzer.rs` owns the FFT plan and buffers and runs the stages. `dsp/spectrum.rs` is the read-only view of one frame's magnitudes with the peak finding. `dsp/seed.rs` is the rough pitch and the alias guard. `dsp/partials.rs` collects the partials. `dsp/fit.rs` is the stiffness fit. `dsp/tuner.rs` maps an estimate to a scale. `dsp/types.rs` holds the values passed between stages, and `dsp/numeric.rs` the checked conversions. Each file opens with a short note on its job, and its unit tests sit beside it. |
| `crates/truepitch-core/tests/` | `zero_alloc.rs`, `accuracy.rs`, `alias_guard.rs`, `low_string.rs`, `poor_fit.rs`, plus `common/` helpers that build synthetic strings. |
| `crates/truepitch-wasm/src/lib.rs` | `TruePitchSession` (plain Rust, testable on the host), `FrameOutcome`, and `WasmPitchSession` (wasm32 only). |
| `crates/truepitch-wasm/tests/fixtures.rs` | A test-only WAV reader and a runner that steps a session across a recording. |
| `web/pitch-worklet.js` | The audio-thread side: ring buffer, hop timing, one `process_frame` call per hop. |
| `web/app.js`, `web/scales.js` | Main-thread UI, settings in `localStorage`, the built-in scales. |
| `web/sw.js` | Service worker: the precache list and the cache name. |
| `web/test/boundary.test.mjs` | Runs the compiled wasm from Node through the calls the worklet makes. |
| `web/test/page.test.mjs` | Checks that `index.html` and `app.js` agree on element ids, and that the About dialog is unstamped in the repository. |
| `web-harness/` | A page that plays a WAV file through the same kind of worklet. It has its own copy of the worklet files, which have drifted from `web/` (TP-14). |

The worklet and the main thread talk by messages. In: `init`, `configure`, `setRootHz`. Out: `ready`, `configured`, `error`, `reading`, and `status` (sent after 4 quiet or unstable hops in a row).

## Decisions, and why

| Decision | Why | What it costs |
|---|---|---|
| **All maths in `truepitch-core`; the wasm crate only forwards.** | The core can be tested on the host with synthetic strings, with no browser. | A thin layer of copying in `WasmPitchSession`, which keeps the last reading in plain fields because `wasm-bindgen` cannot return a struct without allocating. |
| **`f64` everywhere**, including samples. | One numeric type across DSP, frequencies, cents and `B`. No conversions to get wrong. | The browser's `f32` audio is widened to `f64` in the worklet's ring buffer. |
| **No heap allocation per frame.** | An audio thread that waits on the allocator glitches. | Buffers are created once in `DspAnalyzer::new` and passed in by the caller. Error variants hold only `&'static str` and numbers, so building one allocates nothing. |
| **No indexing, no `unwrap`, no raw `as` casts** (Clippy `deny`/`warn` in the workspace `Cargo.toml`). | A bad index or a silent truncation on the audio thread has no good recovery. | More `.get()` chains and helpers such as `usize_to_f64`. Tests return `Result` and use `?`, so a failure shows the real error. |
| **`min_freq_hz` is 28 Hz in the app.** | It must sit below the lowest string you want to tune. A note under it is read as an overtone, an octave high, with no error. 28 Hz covers a 5-string bass low B (30.87 Hz) with room for a flat string. | The search range is wider, so a little more of the spectrum is scored. The accuracy table did not change. |
| **16384-sample frames in the app.** | Accuracy. Worst-case error on clean synthetic strings is about 1.2 to 1.8 cents at this size, and it gets worse with smaller frames (`SPEC.md` section 4.1). | A reading needs about 0.34 s of sound, so a quick pluck can die before one arrives. |
| **Weighted log-HPS for the rough pitch, plus an alias guard.** | Plain HPS reads an octave or a fifth too high when the fundamental is weak, as on low guitar and bass strings. | The guard has thresholds, tuned on synthetic signals and one recording. They are named constants in `dsp.rs`. See TP-15. |
| **The scale's last ratio is the period, and it is degree 0 of the next period.** | So `degree < num_notes` always. A pitch just flat of an octave is degree 0 with a negative offset, not degree 12. | This was a real bug until commit `fb19a5d`, which is why two tests pin it. |
| **"Quiet" and "unstable" frames are return values, not errors.** | They happen constantly. JavaScript used to decide by matching the start of an error message, so renaming a variant would have silently turned every decaying note into a reported error. | `FrameOutcome` is a small public type. A new error variant is a real fault unless `FrameOutcome::from_error` says otherwise. |
| **Plain JavaScript, no framework, no bundler.** | The app can be served as static files and works offline. | Small hand-written helpers. The wasm glue needs `TextDecoder`, which `AudioWorkletGlobalScope` lacks, so `worklet-polyfills.js` supplies it. |
| **A fit-quality limit of 0.008 (`MAX_FIT_RESIDUAL`).** | Without it, about half of noise-only frames read as a note. 0.004 was tried first and refused clean low notes, so it is 0.008. | 0.64% of noise frames still read, and about 5% of wrong string readings survive. The numbers and how to re-measure are in `SPEC.md` section 4.2. |
| **Pin `wasm-bindgen-cli` to the version in `Cargo.lock`.** | The CLI and the library must match exactly, or loading the module fails. | A manual step in the README. |

## Invariants to keep

Break one of these and something that worked will fail, usually silently.

- **`truepitch-core` has no `unsafe`** (`#![forbid(unsafe_code)]`). The counting allocator needs `unsafe`, so it lives in an integration test, `crates/truepitch-core/tests/zero_alloc.rs`.
- **Frame-path functions never allocate.** That covers `extract_partials`, `analyze_frame`, `analyze_and_tune` and `ScalaScale::evaluate`, including its error path. `zero_alloc.rs` counts allocator calls around each.
- **`degree < num_notes` for every pitch.** Two tests in `scala.rs` pin it.
- **`AnalyzerConfig::validate` is the one gate for settings.** After it passes, the rest of the crate does not re-check.
- **`TruePitchError` is `#[non_exhaustive]`.** Match it with a wildcard arm. Adding a variant means adding its `Display` text and extending the test `all_error_variants_implement_display_and_error`.
- **`worklet-polyfills.js` is the worklet's first import**, or the wasm glue fails to load.
- **Change the service worker's `CACHE_NAME` whenever a cached file changes**, or users on the cache-first path keep the old app. Old caches are deleted when the new worker activates. On `localhost` the worker goes to the network first, so you will not see the problem in development.
- **Numbers in `SPEC.md` section 4.1 come from a script, not from reasoning.** If you change the analysis, re-measure and update them. `accuracy.rs` fails if the 16384-sample rows get worse.
- **Message names between worklet and page** (`init`, `configure`, `setRootHz`, `ready`, `configured`, `reading`, `status`, `error`) are an interface with two sides. Change both.

## Recipes

**Add a config field.** Add it to `AnalyzerConfig` and its `Default`, validate it in `validate` with a named bound, add a rejection test in `config.rs`, then thread it through `WasmPitchSession::new` and the worklet's `_buildSession`. The wasm constructor is a public API, so `CLAUDE.md` says to ask first.

**Change an alias-guard threshold.** Write a failing test first, a signal where the current value gives the wrong answer. Then change the constant. `alias_guard.rs` and the weak-fundamental tests in `dsp/analyzer.rs` must still pass, and so must the accuracy table. Say in the commit what signal motivated it.

**Add a built-in scale.** Add an entry to `BUILTIN_SCALES` in `web/scales.js` with an `id`, a `name` and the `.scl` text. Then bump `CACHE_NAME` in `sw.js`.

**Change anything under `web/`.** Run `make test-web`, then try it in a browser. The Node test cannot see the microphone, the `AudioWorklet` or the cache, which is why TP-10 is a manual test.

## Known weak spots

These are in [BACKLOG.md](../BACKLOG.md). They are listed here so you do not mistake them for design.

- **The fit-quality check is tuned on synthetic noise** (TP-11 is done, but its limit is `MAX_FIT_RESIDUAL` in `dsp/fit.rs`, set from synthetic white, pink and brown noise). About 0.6% of noise frames still read. Real rooms are unmeasured; re-measure as described in `SPEC.md` section 4.2 if real recordings disagree.
- **Two copies of the worklet** (TP-14). `web/` and `web-harness/` have drifted apart.
- **Accuracy is measured only on synthetic strings** (TP-12). The original 0.15-cent target was not reached, and the cause is unknown.
- **Little hand testing of the browser app** (TP-10). One machine and microphone have been tried: Firefox and Chrome on Ubuntu with a USB headset, a guitar and a bass (see `TESTING.md`). The app is hosted on GitHub Pages (`docs/deploying.md`), and the hosted copy has had one phone test (Chrome on Android, a ukulele; `TESTING.md`) but no phone install, no iOS test and no tablet test (TP-16, TP-18).
