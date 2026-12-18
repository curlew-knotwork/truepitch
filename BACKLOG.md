# BACKLOG.md — TruePitch Tickets

Rules for all tickets:
- Follow `AGENTS.md` and `CLAUDE.md` strictly.
- Write failing tests first, implement minimal code to pass, then run the `AGENTS.md` Section 2 verification gates.
- `SPEC.md` describes the code as it is. Update it in the same commit as any behaviour change.

---

## Done (TP-01 to TP-09, TP-11 and TP-13)

TP-01 to TP-09 shipped as `v0.1.0` (pre-release). TP-11 and TP-13 came after it. The tickets as first written named some items that were later renamed or never built; the lines below use the real names.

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
| TP-11 | `TruePitchError::PoorFit` and a fit-quality check in `dsp/fit.rs` (`MAX_FIT_RESIDUAL = 0.008`); mapped to `Unstable` at the wasm boundary | Noise-only frames that read fell from 54% to 0.64% on synthetic noise. The limit was measured twice; the first value, 0.004, refused clean low notes. Measurements and how to re-measure: `SPEC.md` section 4.2. Not tested on real rooms. |
| TP-13 | `dsp.rs` split by job into `dsp/` (see `docs/architecture.md`): the analyzer, `Spectrum`, the seed and alias guard, the partial collection, the fit, the scale match, the types and the conversions | Behaviour unchanged: output byte-identical on about 13,000 synthetic frames before and after, and the hand test (guitar and bass, Firefox and Chrome) still worked afterwards (see `TESTING.md`). `extract_partials` went from 145 lines to about 25 and `estimate_f0_seed_hps` from 103 to 41. |

---

## Open

## TP-10: Manual browser test of the PWA
- **Why:** The only automated check of `web/` runs the compiled wasm in Node (`make test-web`). Nothing exercises the microphone, the `AudioWorklet`, the service worker or the cache.
- **Scope:** Walk through `README.md` on a desktop browser: start the tuner, tune a real string, load a custom `.scl`, change the root, go offline and reload, bump the cache name and confirm old caches are removed. Start on Linux with Chrome and Firefox, using a USB headset (Jabra EVOLVE 20 MS) and a USB webcam mic (NexiGo N930E), and compare them on the same strings from the same distance. There is no input-device picker yet (see TP-19), so choose the mic in the browser or the OS. Phones and tablets are TP-18.
- **Done so far:** Firefox 161 on Ubuntu 26.04, Jabra EVOLVE 20 MS, steel-string acoustic guitar and unplugged electric bass, string by string against clip-on tuners (2026-12-18, build `5debd30`). It worked; the bass low E was finicky. Chrome 159 gave the same result. Closing and reopening each browser with the server still running also worked, which is not an offline test (the service worker is network-first on localhost). Recorded in the field-test log in `TESTING.md`.
- **Still open (not recorded as done):** the webcam mic, offline start-up with the server stopped (steps in `TESTING.md`), a custom `.scl` file, changing the root, and the cache bump check.
- **Done when:** Each setup is one row in the field-test log in `TESTING.md`, and `README.md` summarises it under "Known limitations".

## TP-12: Accuracy target and real recordings
- **Why:** `SPEC.md` section 4.1 records about 1.2 to 1.8 cents worst case on clean synthetic strings at 16384 samples. Pure tones, real recordings and noise are not measured. The 0.15-cent target from the old TP-05 text was not reached, and the cause is not known (candidates: parabolic interpolation on linear instead of log magnitude, window bias).
- **Scope:** Measure pure tones and a few real recordings (`TESTING.md`). Find the cause of the bias. Then either improve it or write down the realistic target.
- **Also:** A synthetic 55 Hz string at 48 kHz with `B` of 0 or 1e-5 fails with `UnphysicalInharmonicity` (fitted `B` about -1.5e-4) and with `B` of 2e-4 reads about 3 cents off. Find out why.
- **Also:** At $B = 0.01$ (short piano bass strings) the fit-quality check refuses most readings, and the old code was already wrong on most of them by more than 20 cents. Partial 8 sits about 28% above $8 f_0$, which is probably outside the 3% search window. This is untested; find out, and decide whether such strings are in scope (`SPEC.md` section 4.2).
- **Also:** Two synthetic signal sets disagreed on how well a noiseless 41.2 Hz note fits the stiffness line (0.0016 against 0.0042). Find out why, since it bears on how tight the fit-quality limit can be.
- **Tests:** An accuracy test for pure tones, with a tolerance derived from bin spacing.

## TP-14: One copy of the worklet and polyfills
- **Why:** `web/` and `web-harness/` each have their own `pitch-worklet.js` and `worklet-polyfills.js`, and they differ.
- **Scope:** Decide whether the harness needs its own worklet. Share the files, or drop the harness.

## TP-15: Validate the alias-guard thresholds on real strings
- **Why:** The guard's constants (0.08 ratio tolerance, 15% amplitude share, and others in `dsp/seed.rs`) were tuned on synthetic signals and one recording (apparently a guitar low E).
- **Scope:** Run guitar and bass recordings with weak fundamentals through it. Adjust the constants only with a failing test that shows why.

## Phones and tablets

The goal: anyone can open a link in Chrome on Android or Safari on iPhone and iPad, allow the microphone, and use the app, with no adb or other developer tools. The microphone only works on `localhost` or HTTPS, so this needs a hosted HTTPS copy (TP-17). Order: TP-16, TP-17, TP-10, TP-18. TP-11 (rejecting poor fits) is done, but only on synthetic noise, so test a real room when you test a phone.

## TP-16: Make the PWA installable and usable on a phone
- **Why:** Chrome's install criteria (web.dev, "What does it take to be installable?") include 192px and 512px icons. `web/manifest.json` lists only `icon.svg`. `web/index.html` has no `apple-touch-icon`, which iOS Safari uses for the home-screen icon (from memory; not checked against Apple's documentation). `web/styles.css` originally had one `@media` rule, for dark mode, and the layout had never been checked on a device. One phone has since used the app (TP-18), but whether the layout looked right was not recorded. The service worker serves cached files first, so a forgotten `CACHE_NAME` bump leaves users on an old version.
- **Scope:**
  - Render `icon-192.png`, `icon-512.png` and a maskable icon from `web/icon.svg` (ImageMagick or Inkscape), list them in the manifest, add `apple-touch-icon`, and add them to the service worker's precache list.
  - Stamp `CACHE_NAME` with the build, for example the commit hash, so it cannot be forgotten. (Done for the published copy by `scripts/build-pages.sh`; see TP-17.)
  - Layout on narrow screens. **Done so far** (checked in headless Chrome screenshots only, never on a device): form fields are 16px text and 44px tall, the settings summary and the smoothing checkbox row are tap-sized, the page respects the safe-area insets, the button hover colour applies only where hovering exists, and a phone held sideways (landscape, under 32rem tall) gets two columns so **Start Tuner** stays in view. Tablets and desktops keep the single centred column. **Still to check on a real device:** that iOS Safari no longer zooms in when a field is tapped, that nothing sits under a notch or the home bar, how it looks at 320px wide, and dark mode (an attempt to render it headless showed the light theme, so it is untested).
  - **Open, deliberately not changed:** on a tablet or desktop the app is one 30rem column in a large empty screen. It works, but a larger layout (bigger note name and meter) would use the space. That is a design choice for the maintainer.
  - Check whether the screen sleeps while tuning; if it does, consider the Screen Wake Lock API (ask first: it is new behaviour).
  - Add a "How to install on your phone" section to `README.md`: Chrome, then Install app, on Android; Safari, then Share, then Add to Home Screen, on iPhone. Mark each step untested until someone has done it.
- **Tests:** `make test-web` still passes. Every file in the precache list exists. Install on a real Android device (TP-18).

## TP-17: Host the app on GitHub Pages
- **Why:** Before this, every user had to build from source. `web/pkg/` is git-ignored, so Pages has nothing to serve until a build step creates it.
- **Scope:** Add a GitHub Actions workflow that installs the pinned `wasm-bindgen-cli` (the version in `Cargo.lock`, currently 0.2.130), runs `make web-pkg`, and publishes `web/` to Pages. The app uses only relative paths and the manifest scope is `./`, so a `/truepitch/` subpath should work; confirm it. Confirm that Pages serves `.wasm` as `application/wasm`; the app has a fallback if it does not.
- **Done so far:** `.github/workflows/pages.yml` and `scripts/build-pages.sh` exist (see `docs/deploying.md`). The build script was run locally and its output served under a `/truepitch/` prefix. The workflow ran on GitHub: the first run built but could not deploy because Pages was off; Pages was then enabled and the next run deployed. The live copy is at https://tiuin.github.io/truepitch/ (it was at curlew-knotwork.github.io/truepitch until the account was renamed). A scripted headless Chrome run with a fake microphone tuned a synthetic 110 Hz string from it, and reloaded and tuned again with the network off (details in `docs/deploying.md`). Pages was enabled at the maintainer's instruction.
- **Done:** Pages is enabled, the workflow runs green, the hosted address opens and tunes (in headless Chrome, with a fake microphone), and the README links to it. **Not yet:** a hand test of the live copy on a real device, which is TP-18.

## TP-18: Test on Android phone, Android tablet and iPad
- **Why:** Phone microphones and browsers differ from a desktop. Unknown until tried: whether Chrome on Android and Safari on iOS honour the request to turn off echo cancellation, noise suppression and auto-gain (`web/app.js`), what sample rate they run at, how well a phone microphone carries a low bass fundamental (the alias guard may have to do the work), and how the app behaves when it goes to the background or a call arrives. Firefox had worklet problems earlier in this project, so test Safari's `AudioWorklet` and the `TextDecoder` polyfill specifically. caniuse lists `AudioWorklet` as supported from iOS Safari 14.5.
- **Scope:** Open the hosted URL from TP-17 in a normal browser, with no cable. Devices planned: a OnePlus phone, Lenovo IdeaPad tablet (Android), and an iPad when one is available. Install it from the browser. Tune open strings one at a time. Go offline and reload. For each device record: browser and version, the **Sample Rate** readout, **Input Level**, **Partials**, whether the status reaches **Tracking**, and any note read an octave off.
- **Debugging:** With a USB cable and `adb reverse tcp:8080 tcp:8080`, `http://localhost:8080` counts as a secure context on Android, and desktop Chrome's `chrome://inspect` gives a console. This is a developer aid only and users never need it. An iPad cannot reach this PC's localhost, so it needs the hosted URL.
- **Done so far:** OnePlus 11 5G, OxygenOS 16.0.5, Chrome, a GCEA ukulele, on the hosted copy (`cf9fa6c`, 2026-12-18): reported as "worked fine". Recorded in `TESTING.md`, with what was not recorded: the readouts, per-string results, install, offline and layout. The lowest ukulele string is around 260 Hz, so this says nothing about low bass notes on a phone microphone.
- **Still open:** the Sample Rate and Input Level readouts on the phone; a guitar or bass on a phone; installing it; airplane-mode offline; screen sleep while tuning; whether the layout looked right; the Lenovo tablet; Safari on an iPhone or iPad.
- **Done when:** The results are written into the README "Known limitations" section, and anything broken has its own ticket.

## TP-19: Input device picker (proposed, needs approval)
- **Why:** The app asks the browser for "the default microphone", so comparing two mics means changing the browser or OS setting. A picker would make that easy on a desktop with several inputs, and on phones with more than one mic.
- **Scope:** List audio inputs with `navigator.mediaDevices.enumerateDevices()` after permission is granted, let the user choose one, pass `deviceId` to `getUserMedia`, and remember the choice in settings. Label it in the UI and handle a device being unplugged.
- **Ask first:** `CLAUDE.md` says to stop and ask before behaviour not covered by `SPEC.md`. This is proposed only. Drop it if you would rather switch devices in the browser.
