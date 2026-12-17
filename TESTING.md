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
| `crates/truepitch-core/src/*.rs` (`mod tests`) | Parsing, config bounds, error messages, scale matching, the DSP stages on synthetic strings, weak-fundamental guitar and bass. |
| `crates/truepitch-core/tests/accuracy.rs` | `f0` error on clean synthetic strings stays within the figures in `SPEC.md` section 4.1. |
| `crates/truepitch-core/tests/low_string.rs` | A 5-string bass low B (30.87 Hz) is read at its own pitch with the app's 28 Hz limit, and an octave high with a 40 Hz limit. |
| `crates/truepitch-core/tests/alias_guard.rs` | A weak-fundamental note above 100 Hz is not read an octave high, at two noise levels. |
| `crates/truepitch-core/tests/zero_alloc.rs` | A counting allocator proves `analyze_frame`, `analyze_and_tune` and `ScalaScale::evaluate` make no heap calls. This is an integration test because the allocator needs `unsafe`. |
| `crates/truepitch-wasm/src/lib.rs` | Which errors count as "no pitch this frame". |
| `crates/truepitch-wasm/tests/fixtures.rs` | WAV reading, stepping a session across a recording, and the optional real-WAV check. |
| `web/test/boundary.test.mjs` | The compiled wasm, called from Node the way the worklet calls it. Run with `make test-web`. |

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

## Not tested automatically

The microphone, the `AudioWorklet`, the service worker and offline caching have no automated test. See `BACKLOG.md` TP-10.

Keep audio decoding in test code (`tests/`), not in `truepitch-core` or `truepitch-wasm`.
