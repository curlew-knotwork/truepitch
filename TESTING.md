# Testing

## The checks that must pass

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check -p truepitch-wasm --target wasm32-unknown-unknown
```

`make verify` runs these plus the optional real-recording check, a wasm32 Clippy run and `node --check` on every script. When you change `web/` or the wasm boundary, also run `make test-web`.

## Where the tests are

| Location | What it checks |
|---|---|
| `crates/truepitch-core/src/` (`mod tests`, including `dsp/`) | Parsing, config bounds, error messages, scale matching, the DSP stages on synthetic strings, weak-fundamental guitar and bass. |
| `crates/truepitch-core/tests/accuracy.rs` | `f0` error on clean synthetic strings stays within the figures in `SPEC.md` section 4.1. |
| `crates/truepitch-core/tests/low_string.rs` | A 5-string bass low B (30.87 Hz) is read at its own pitch with the app's 28 Hz limit, and an octave high with a 40 Hz limit. |
| `crates/truepitch-core/tests/alias_guard.rs` | A weak-fundamental note above 100 Hz is not read an octave high, at two noise levels. |
| `crates/truepitch-core/tests/poor_fit.rs` | Noise-only frames read less than 3% of the time, and clean low notes are not refused (the fit-quality check, `SPEC.md` section 4.2). |
| `crates/truepitch-core/tests/zero_alloc.rs` | A counting allocator proves `analyze_frame`, `analyze_and_tune` and `ScalaScale::evaluate` make no heap calls. This is an integration test because the allocator needs `unsafe`. |
| `crates/truepitch-wasm/src/lib.rs` | Which errors count as "no pitch this frame". |
| `crates/truepitch-wasm/tests/fixtures.rs` | WAV reading, stepping a session across a recording, and the optional real-WAV check. |
| `web/test/boundary.test.mjs` | The compiled wasm, called from Node the way the worklet calls it. Run with `make test-web`. |
| `web/test/page.test.mjs` | `index.html` and `app.js` agree: every id the script looks up exists, ids are unique, the About dialog is unstamped in the repository. Run with `make test-web`. |

Test helpers for synthetic strings live in `crates/truepitch-core/tests/common/mod.rs`.

## How to write a DSP test here

- Build the signal from known `f0` and `B`, so the right answer is known.
- Derive tolerances from the bin spacing (`sample_rate_hz / frame_size`), not from a number that happens to pass.
- Return `Result<(), Box<dyn std::error::Error>>` and use `?`. Use `assert_eq!` with the input in the message, so a failure shows the values.
- Prove a new test can fail: break the code it guards, watch it fail, then restore.

## Testing with a real recording

The test-only WAV reader accepts mono 16-bit or 24-bit PCM.

```bash
make fixture SRC=path/to/string.mp3 OUT=./test.wav SR=48000   # convert, then run the check
TRUEPITCH_TEST_WAV=$PWD/test.wav cargo test -p truepitch-wasm --test fixtures optional_real_wav_fixture_check -- --nocapture
make serve-harness                                           # plays test.wav through the worklet at http://127.0.0.1:8081/
```

Conversion needs `ffmpeg` (or `sox`, `mpg123`, `cvlc` for MP3). `*.wav` and `*.mp3` are git-ignored, so recordings are never committed.

Sources of single-note string and piano recordings: VSCO-2-CE, FreePats, SFZ Instruments, Freesound, Musical Artifacts. Check each recording's licence before you use or share it.

## Field tests (by hand)

The automated tests cannot hear a real string. This log records what a person did with a real microphone, instrument and browser. Keep it light: one row per setup.

| Date | Build | OS and browser | Microphone | Instrument and strings | How | Result |
|---|---|---|---|---|---|---|
| 2026-12-18 | `5debd30`, `make serve-web`, local page | Ubuntu 26.04, Firefox 161 | Jabra EVOLVE 20 MS (USB headset) | Steel-string acoustic guitar: E A D G B E. Electric bass, unplugged: E A D G. | Each string was checked with a clip-on tuner. Then each string was played into the app one at a time and compared with the clip-on tuner. | Worked on every string. The bass low E (about 41 Hz) was finicky but worked. |
| 2026-12-18 | `5debd30` (code unchanged through `4bc0206`), `make serve-web`, local page | Ubuntu 26.04, Chrome 159 | Jabra EVOLVE 20 MS (USB headset) | As the Firefox row. | As the Firefox row. | Same result as the Firefox row. |
| 2026-12-18 | `187f45d` (the `dsp/` split; `make serve-web` rebuilds the wasm on every run), local page | Ubuntu 26.04, Firefox 161 and Chrome 159 | Jabra EVOLVE 20 MS (USB headset) | Steel-string acoustic guitar: E A D G B E. Electric bass, unplugged: E A D G. | Re-ran the earlier hand test after the `dsp.rs` refactor. | Still worked in both browsers. Not recorded: whether each string was re-checked against the clip-on tuner, and whether the bass low E was as finicky as before. |
| 2026-12-18 | `cf9fa6c`, the hosted copy, then at curlew-knotwork.github.io/truepitch (the account is now `tiuin`; same build) | OnePlus 11 5G, OxygenOS 16.0.5 (Android), Chrome (version not recorded) | phone's own microphone | GCEA ukulele. String material and exact tuning not recorded. | Opened the hosted page in the phone's browser and tuned the ukulele. What it was compared against is not recorded. | Reported as "worked fine". Not recorded: per-string results, the Sample Rate and Input Level readouts, the status shown, room noise, installing it, offline, the layout or screen behaviour. |

Commit hashes in this file and the other docs were renumbered on 2026-12-18, when the repository history was rewritten to replace the author email address (file contents are identical; the hashes are not). They refer to the rewritten history. The cache name `truepitch-fb6f08b` on the live site, in `docs/deploying.md`, is the one exception: it was the cache name of the first build deployed, made from the commit that is now `cf9fa6c`. Later deploys carry their own hash, so the live site no longer uses it.

Not recorded for the Ubuntu rows: the Sample Rate and Input Level readouts, room noise, readings in cents, the webcam mic, a custom `.scl` file, and offline start-up with the server stopped.

**Other hand checks**
- 2026-12-18, Firefox 161 and Chrome 159: closed the browser, reopened it and reloaded the app, with `make serve-web` still running. It loaded and worked. This is **not** an offline test. On `localhost` the service worker asks the network first (`web/sw.js`), so a running server is always used.
- **To test offline start-up:** load the page once, stop the server (Ctrl+C in the `make serve-web` terminal), then reload. The page and the tuner should still work from the service worker's cache. The Offline badge follows the browser's own online or offline state, so stopping the server will not show it. To see the badge in Chrome, use DevTools, Network tab, Offline.

**To add a row**
- **Build:** the commit (`git describe --tags --always`) and how you ran it.
- **Microphone:** the name, and how it connects.
- **Instrument and strings:** which ones you played.
- **How:** what you compared against. A clip-on tuner or another tuner app is an independent check. The app agreeing with itself is not.
- **Result:** per string, say worked, finicky or failed. For anything not "worked", write what you saw: the badge it stuck on, a note read an octave off, a reading that jumped around. Add the Sample Rate and Input Level readouts if you can.
- **Say "not recorded"** for anything you did not check. A row says what was done and claims no more.
- **If something failed,** add a ticket to `BACKLOG.md` and link it from the row.

## Not tested automatically

The microphone, the `AudioWorklet`, the service worker and offline caching have no automated test. The field-test log above covers the microphone and `AudioWorklet` on one Ubuntu machine in two browsers, and on one Android phone in Chrome. No row covers Safari or iOS, or the service worker with the server stopped on a real device. See `BACKLOG.md` TP-10 for what is still open.

Keep audio decoding in test code (`tests/`), not in `truepitch-core` or `truepitch-wasm`.
