# BACKLOG.md — TruePitch Tickets

Rules for all tickets:
- Follow `AGENTS.md` and `CLAUDE.md` strictly.
- Write failing tests first, implement minimal code to pass, then run the `AGENTS.md` Section 2 verification gates.
- `SPEC.md` describes the code as it is. Update it in the same commit as any behaviour change.

---

## Done (TP-01 to TP-09)

Shipped as `v0.1.0` (pre-release). The tickets as first written named some items that were later renamed or never built; the lines below use the real names.

| Ticket | What it delivered | Notes |
|---|---|---|
| TP-01 | Cargo workspace, strict Clippy lints, `#![forbid(unsafe_code)]` | |
| TP-02 | `AnalyzerConfig` + `validate`, `TruePitchError` | Originally `AnalyzerConfig::new`; the struct is built with a literal. `InvalidArgument` was added later for bad function arguments. |
| TP-03 | `ScalaScale::parse` and `ScalaScale::evaluate` | Originally `from_scl` / `nearest_target`. The `1..=128` note-count limit in the ticket is not enforced. |
| TP-04 | `DspAnalyzer::new` plans the FFT and allocates every buffer once. Zero-allocation tests. | `ScratchBuffer` was never built; `DspAnalyzer` does its job. Tests are in `crates/truepitch-core/tests/zero_alloc.rs`. |
| TP-05 | Spectrum, RMS, `f0` seed (weighted log-HPS) | Hann window is periodic, not symmetric. The ticket's 0.15-cent target was **not met**; see TP-12. |
| TP-06 | Partial extraction, weighted `B` fit, `analyze_frame`, `analyze_and_tune` | Returns `(FrameAnalysis, InharmonicityEstimate)`; there is no `fundamental_hz` field. |
| TP-07 | `truepitch-wasm`: `TruePitchSession` (plain Rust) and `WasmPitchSession` | `process_frame` returns a `FrameOutcome` (`SPEC.md` section 6). |
| TP-08 | `web/` PWA: manifest, service worker, `AudioWorklet` bridge | Manual offline check still open; see TP-10. |
| TP-09 | Alias guard for weak fundamentals, `partials_used` and `rms_db` readouts, 16384-sample frames, `v0.1.0` | The guard has no frequency limit, so it also rescues notes above 100 Hz. |

---

## Open

## TP-10: Manual browser test of the PWA
- **Why:** The only automated check of `web/` runs the compiled wasm in Node (`make test-web`). Nothing exercises the microphone, the `AudioWorklet`, the service worker or the cache.
- **Scope:** Walk through `README.md` on at least one desktop browser and one phone: start the tuner, tune a real string, load a custom `.scl`, change the root, go offline and reload, bump the cache name and confirm old caches are removed.
- **Done when:** The results (browser, sample rate, what worked) are written into the "Known limitations" section of `README.md`.

## TP-11: Reject poor fits
- **Why:** A fit through almost any three peaks looks valid. 19 of 40 frames of white noise gave a `Reading` (about 44 Hz, 3 partials), so a noisy room can show a confident wrong note.
- **Scope:** Add a fit-quality check, for example the weighted residual of the regression, or a minimum count of partials near their predicted positions. Return `UnphysicalInharmonicity` or `InsufficientPartials` when it fails. Choosing the threshold is a design decision: ask first.
- **Tests:** Fixed-seed white noise gives `Unstable` for every frame; the accuracy table in `SPEC.md` section 4.1 does not get worse.

## TP-12: Accuracy target and real recordings
- **Why:** `SPEC.md` section 4.1 records about 1.2 to 1.8 cents worst case on clean synthetic strings at 16384 samples. Pure tones, real recordings and noise are not measured. The 0.15-cent target from the old TP-05 text was not reached, and the cause is not known (candidates: parabolic interpolation on linear instead of log magnitude, window bias).
- **Scope:** Measure pure tones and a few real recordings (`TESTING.md`). Find the cause of the bias. Then either improve it or write down the realistic target.
- **Also:** A synthetic 55 Hz string at 48 kHz with `B` of 0 or 1e-5 fails with `UnphysicalInharmonicity` (fitted `B` about -1.5e-4) and with `B` of 2e-4 reads about 3 cents off. Find out why.
- **Tests:** An accuracy test for pure tones, with a tolerance derived from bin spacing.

## TP-13: Split `dsp.rs` by job
- **Why:** `dsp.rs` is about 1,440 lines. `extract_partials` is 145 lines and `estimate_f0_seed_hps` is 101.
- **Scope:** Move, without changing behaviour: types; spectrum; `f0` seed and alias guard; partial search; the `B` fit; tuner mapping. Keep the public names exported from `lib.rs` unchanged. One module per commit, each under about 250 changed lines.
- **Tests:** All existing tests pass unchanged; `SPEC.md` section 3.1 lists the new modules.

## TP-14: One copy of the worklet and polyfills
- **Why:** `web/` and `web-harness/` each have their own `pitch-worklet.js` and `worklet-polyfills.js`, and they differ.
- **Scope:** Decide whether the harness needs its own worklet. Share the files, or drop the harness.

## TP-15: Validate the alias-guard thresholds on real strings
- **Why:** The guard's constants (0.08 ratio tolerance, 15% amplitude share, and others in `dsp.rs`) were tuned on synthetic signals and one recording (apparently a guitar low E).
- **Scope:** Run guitar and bass recordings with weak fundamentals through it. Adjust the constants only with a failing test that shows why.
