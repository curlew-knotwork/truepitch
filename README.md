# TruePitch

A musical stringed-instrument tuner that can tune to any [Scala (`.scl`)](https://www.huygens-fokker.org/scala/scl_format.html) scale, not only twelve-tone equal temperament. It is built for plucked and struck strings, so it also corrects for string stiffness. It runs inside your browser; it works offline; the audio is processed inside of your device (it isn't sent anywhere).

> **Status: early pre-release, version 0.2.0 (not yet tagged or released; the latest release is `v0.1.0`).** The signal processing is tested on synthetic strings and one recording (apparently a guitar low E, strongest peak near 82 Hz). The browser app has been tried by hand on one Ubuntu machine (a USB headset mic, an acoustic guitar and an electric bass) in Firefox and Chrome, and on one Android phone (Chrome, a ukulele), recorded in [`TESTING.md`](TESTING.md). Nothing else has been tried. Read [Known limitations](#known-limitations) before relying on it.

## Why another tuner?

A stiff string does not vibrate in exact multiples of its pitch. Its overtones come out slightly sharp, and the effect is biggest on thick, short or wound strings. A tuner that reads one peak, or assumes perfect overtones, can call a string out of tune when it is not.

TruePitch measures several overtones in each note, fits the string's stiffness curve (the inharmonicity coefficient `B`), and works back to the pitch the string would have with no stiffness. It then compares that pitch with the nearest degree of the scale you chose.

New to cents, inharmonicity or Scala files? [`BACKGROUND.md`](BACKGROUND.md) explains the terms and points to further reading.

Tools exist that measure inharmonicity (mostly for pianos) and tools that design Scala scales. TruePitch puts both in an offline browser tuner that listens to a live string. It is also meant to be a small, readable example of real-time DSP in Rust and WebAssembly.

## Try it

**The quickest way:** open <https://tiuin.github.io/truepitch/> in a browser and press **Start Tuner**. It is a copy of the app built from `main` by GitHub Actions (see [`docs/deploying.md`](docs/deploying.md)), served over HTTPS, which the microphone needs. It is still a pre-release, but so far seems to work OK. It has been tried on one Android phone (Chrome browser, against an acoustic guitar, electric bass guitar, ukulele, ...), and not yet on a tablet or an iPhone or iPad, so it is not known whether it works there. On a real machine, the hand tests in [`TESTING.md`](TESTING.md) used the local build below, not this copy. It has also been tested on a Linux PC with a USB headset microphone.

**Let me know if you have tried it**
If you have tried it on different kinds of devices (Android, iPhone) and against different kinds of instruments, let me know by [opening an issue](https://github.com/tiuin/truepitch/issues/new). Please say which device and browser, which instrument and strings, and what happened (worked, finicky or failed). If you can, include what the **Sample Rate** and **Input Level** readouts showed.
[`TESTING.md`](TESTING.md) tries to keep a list of such manual tests.

**To build it yourself,** there is no prebuilt download. You need a Unix shell (developed on Linux), `make`, `python3`, and:

1. **Rust**, from [rustup.rs](https://rustup.rs). It is developed on Rust 1.100; no older version has been tried. Add the WebAssembly target:
   ```bash
   rustup target add wasm32-unknown-unknown
   ```
2. **The `wasm-bindgen` command-line tool**, at the same version as the library in `Cargo.lock` (currently 0.2.130). Different versions refuse to work together.
   ```bash
   cargo install wasm-bindgen-cli --version 0.2.130
   ```
   `cargo install` puts the tool in `~/.cargo/bin`, which must be on your `PATH` for `make` to find it. Check with `wasm-bindgen --version`. If it says "command not found", add the directory for this terminal:
   ```bash
   export PATH="$HOME/.cargo/bin:$PATH"
   ```
   To keep it for new terminals, put that line in `~/.bashrc` (or `~/.zshrc`). The `rustup.rs` installer normally sets this up for you, but a terminal that was already open, or a Rust installed another way (for example from your distribution's packages), may not have it.

Then:

```bash
git clone https://github.com/tiuin/truepitch
cd truepitch
make serve-web
```

If `make serve-web` stops with `Error: wasm-bindgen not found on PATH`, run the `export` line above and try again.

Open <http://127.0.0.1:8080/> and press **Start Tuner**. The browser asks for microphone access. Microphone capture only works on `localhost` / `127.0.0.1` or over HTTPS, so opening `index.html` straight from disk will not work. It needs a browser that supports `AudioWorklet`. Firefox 161 and Chrome 159 on Ubuntu have been tried by hand with this local build, and Chrome on Android with the hosted copy; no other browser has (see [Known limitations](#known-limitations)).

## Using the tuner

1. Press **Start Tuner** and allow the microphone.
2. Play **one note at a time** and let it ring. The tuner needs about a third of a second of sound for each reading, then updates about every 40 ms.
3. Read the display:

   | Readout | Meaning |
   |---|---|
   | Note / Degree | The nearest scale degree. With 12-TET and a 440 Hz root it shows a note name such as `A2`. With any other scale or root it shows `Deg N`, counting up from the root. |
   | Cents | How far you are from that degree. `+` is sharp and `-` is flat. It is highlighted within 3 cents, and lightly within 10. |
   | Measured f<sub>0</sub> | The pitch after correcting for stiffness. |
   | Target | The frequency of the nearest degree. |
   | Inharmonicity B | The fitted stiffness. Values run from about 0.00001 on thin guitar strings to about 0.01 on short piano bass strings. |
   | Partials | How many overtones went into the fit. It needs at least 3. |
   | Input Level | Signal level in dBFS. |
   | Sample Rate | The rate your browser's audio runs at. |

   The status badge shows **Listening** (waiting), **Tracking** (reading a pitch), **Quiet** (below the noise floor) or **Searching** (there is sound but no clear pitch).

4. Open **Tuning & Input Settings** to change:
   - **Scale:** 12-TET, 5-limit just intonation, Pythagorean, quarter-comma meantone or 19-TET, or **Load .scl file** for your own.
   - **Root Reference (Hz):** the frequency of degree 0. The default is 440, so degree 0 is A. The scale repeats at its period (usually the octave) above and below the root.
   - **Noise Floor (dBFS):** frames quieter than this are ignored. Raise it in a noisy room. The default is -65.
   - **Smooth meter display:** averages the readout so the needle moves less.

   Your choices are saved in your browser's local storage, on your device.

5. The **i** button at the top right opens **About**: a short description, the version, the developer and the build date. On the hosted copy these are stamped in by the build. If you run the app from a plain checkout (`make serve-web`), it says "development build" and "unknown" and does not guess.

The tuner looks for fundamentals from 28 Hz to 1500 Hz. That covers a 5-string bass (low B is 30.9 Hz) up to the top of a guitar neck. A string tuned more than about 2 semitones below a standard low B falls under the limit and is read an octave high.

### Offline use

After the first load, a service worker keeps the app's files so it can start without a network, and an **Offline** badge appears when the browser is offline. The app's only network request is for its own files. Starting it with the server stopped has not been tested by hand. On the hosted copy, a scripted browser run reloaded and tuned with the network switched off (emulated, with a fake microphone; see [`docs/deploying.md`](docs/deploying.md)). Restarting the browser with the server still running worked in Firefox and Chrome, but on `localhost` that goes to the network, so it does not test the cache.

## Known limitations

**Not yet verified**
- By hand, on a computer, only one machine and microphone have been tried: Ubuntu, a USB headset mic, a steel-string acoustic guitar (E A D G B E) and an unplugged electric bass (E A D G), each string cross-checked against a clip-on tuner, in Firefox and in Chrome. It worked in both. The hosted copy has also had one hand test on an Android phone (OnePlus 11 5G, Chrome, a ukulele), reported as working, with few details recorded. Other microphones, other browsers, tablets, iPhones and iPads, a guitar or bass on a phone, and offline start-up with the server stopped have not been tested by hand. The only automated browser-side check runs the compiled WebAssembly in Node.
- The accuracy figures below come from synthetic signals. The hand test compared the app with clip-on tuners but recorded no figures in cents, and room noise was not recorded. Apart from that, real rooms and real microphones are not measured, and there is one recording, apparently a guitar low E.

**Accuracy**
- On clean synthetic strings from 82 to 440 Hz, the worst error was about 1.2 cents at 44.1 kHz and 1.75 cents at 48 kHz, with the app's frame size. Smaller frames are worse. The initial design target of 0.15 cents (wild guess / stab in the dark) was not reached -- the reason is not studied or known yet. It feels better just to state what it has been able to achieve so far, and then iterate in future if needed. [`SPEC.md`](SPEC.md) section 4.1 has the table.
- Pure tones are not measured. Noise is measured only with synthetic noise (see below).

**What it cannot do**
- **Built for strings; tried on a few.** The method assumes a plucked or struck string with several clear overtones. It has been tried by hand on a guitar, an electric bass and a ukulele. Mandolin, piano and harp are in scope in [`SPEC.md`](SPEC.md) but have not been tried. Bowed strings, wind instruments and voice have not been tried either, and a pure or very mellow tone gives no reading (below).
- **One note at a time.** Chords and several strings ringing together will confuse it.
- **A pure tone shows "Searching".** The fit needs at least 3 overtones, so a sine wave, a tuning fork or a very mellow tone will not give a reading.
- **A quiet low string is harder.** In the hand test, the low E of an unplugged electric bass (about 41 Hz) worked but was finicky. The cause has not been investigated.
- **Slow to respond.** Each reading uses about 0.34 seconds of sound. A pluck that dies away quickly may never produce one.
- **Limited range.** Fundamentals below 28 Hz or above 1500 Hz are not found, which leaves out the top of a piano and a bass tuned lower than low B. A note just under the limit is not rejected: it is read an octave high, with no warning.
- **Noise can still fool it, much less than it did.** The app checks that the overtones it found lie on one string's stiffness curve, and shows **Searching** when they do not. On synthetic white, pink and brown noise, about 0.6% of frames still produced a reading, down from about half before the check. Speech, clatter and real rooms were not measured. In a noisy room, trust the **Partials** count and the **Quiet** badge, and raise the noise floor. Details are in [`SPEC.md`](SPEC.md) section 4.2.
- **Fixed internal settings.** The app always uses 16384-sample frames, 8 overtones and a 28 to 1500 Hz search range.

**Octave and fifth mistakes**
- When a string's fundamental is much weaker than its overtones, simple pitch detection reads an octave or a fifth too high. TruePitch has a guard against this. Its thresholds were tuned on synthetic strings and one recording, so some real strings may still be misread.

**Scala support**
- `.scl` files only. There is no `.kbm` keyboard mapping; the root is one frequency you type in.
- Ratios must ascend, and the last one is the scale's period.

**Distribution**
- The hosted copy is a pre-release, built from `main` on every change to the app. It has had one hand test on an Android phone (OnePlus 11 5G, Chrome, a ukulele; reported as working, with few details recorded) and none on a tablet, iPhone or iPad. There is no installer and no crates.io release. You can also build from source.

## How it works

For each frame of 16384 samples, `truepitch-core`:

1. Applies a Hann window and takes the FFT.
2. Finds a rough pitch with a harmonic product spectrum, which scores each candidate pitch by the strength of its multiples. A guard replaces an octave or fifth that is probably an alias.
3. Looks near each multiple of that pitch (within 3%) for a spectral peak, and refines each peak's frequency by parabolic interpolation.
4. Fits `(f_n / n)^2 = f0^2 + f0^2 * B * n^2` by weighted least squares across the peaks. That gives the true `f0` and the stiffness `B`.
5. Folds `f0` into the scale's period, picks the nearest degree, and reports the distance in cents.

The per-frame path allocates no memory. A test that counts allocator calls checks this.

## Using the Rust library

`truepitch-core` has no browser or audio dependencies. Add it from git:

```toml
[dependencies]
truepitch-core = { git = "https://github.com/tiuin/truepitch" }
```

```rust
use truepitch_core::{AnalyzerConfig, DspAnalyzer, PartialPeak, ScalaScale, TruePitchError};

const TWELVE_TET: &str = "12-TET\n12\n100.0\n200.0\n300.0\n400.0\n500.0\n600.0\n700.0\n800.0\n900.0\n1000.0\n1100.0\n1200.0\n";

fn tune(samples: &[f64]) -> Result<(), TruePitchError> {
    let config = AnalyzerConfig {
        sample_rate_hz: 48_000.0,
        frame_size: 16_384,
        min_freq_hz: 28.0,
        max_freq_hz: 1_500.0,
        max_partials: 8,
        noise_floor_db: -65.0,
    };
    let mut analyzer = DspAnalyzer::new(config)?;
    let scale = ScalaScale::parse(TWELVE_TET)?;

    // Allocate once; reuse for every frame.
    let mut partials = vec![
        PartialPeak { harmonic_number: 0, frequency_hz: 0.0, amplitude: 0.0 };
        config.max_partials
    ];

    // `samples` must hold exactly `frame_size` values. Nothing below allocates.
    let (_analysis, reading) = analyzer.analyze_and_tune(samples, &mut partials, &scale, 440.0)?;
    println!(
        "{:.2} Hz, degree {}, {:+.1} cents from {:.2} Hz, B = {:.2e}",
        reading.f0_hz, reading.degree, reading.cents_offset, reading.target_hz,
        reading.inharmonicity_b,
    );
    Ok(())
}
```

Fed a synthetic 110 Hz string with `B = 0.0004`, this prints `110.06 Hz, degree 0, +0.9 cents from 110.00 Hz, B = 3.69e-4`. A frame of the wrong length returns `FrameLengthMismatch`. Quiet frames return `SignalBelowNoiseFloor`; that is normal between notes, so skip the frame. Every error is documented on [`TruePitchError`](crates/truepitch-core/src/error.rs).

## Project layout

| Path | What it is |
|---|---|
| `crates/truepitch-core` | The DSP and Scala engine. Pure Rust, `#![forbid(unsafe_code)]`. |
| `crates/truepitch-wasm` | A thin `wasm-bindgen` layer over the core. No DSP of its own. |
| `web/` | The offline PWA and its `AudioWorklet`. |
| `web-harness/` | A page that plays a WAV file through the same worklet, for testing without a microphone. |
| `scripts/` | Helpers for the Makefile: local server, WAV conversion, verification. |
| [`docs/`](docs/README.md) | For developers and coding agents: the architecture and its decisions, how to deploy it, how LLM-assisted work was done and checked here, and the reviewer prompts. |
| [`BACKGROUND.md`](BACKGROUND.md) | Terms, concepts and references for newcomers to tuning and string acoustics. |
| [`SPEC.md`](SPEC.md) | How the code behaves, including measured accuracy. |
| [`BACKLOG.md`](BACKLOG.md) | What is done and what is next. |
| [`TESTING.md`](TESTING.md) | Where the tests are and how to test with a recording. |
| [`AGENTS.md`](AGENTS.md), [`CLAUDE.md`](CLAUDE.md) | Engineering rules for contributors and AI assistants. |

## Developing

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check -p truepitch-wasm --target wasm32-unknown-unknown
make test-web      # the compiled wasm called from Node, and a check that index.html and app.js agree (needs Node 20+)
make verify        # tests, Clippy, wasm32 check and Clippy, and a syntax check of the web scripts (does not run test-web)
```

Other `make` targets:

| Target | What it does |
|---|---|
| `make web-pkg` | Builds the wasm and writes it to `web/pkg` (git-ignored). |
| `make serve-web` | `web-pkg`, then serves `web/` on port 8080. |
| `make pkg` | Builds the wasm into `web-harness/pkg`. |
| `make serve-harness` | `pkg`, then serves the WAV harness on port 8081. It plays `./test.wav`. |
| `make fixture SRC=in.mp3 [OUT=./test.wav] [SR=48000]` | Converts audio to mono 16-bit WAV and runs the real-recording check. Needs `ffmpeg`, `sox`, `mpg123` or `cvlc`. |
| `make fetch-fixture URL=...` | The same, from a URL. |

The repository follows strict rules: no `unwrap`, `expect` or panics, no heap allocation per frame, and a test for every promise. Read [`AGENTS.md`](AGENTS.md) and [`TESTING.md`](TESTING.md) before sending a change.

## Licence

Apache-2.0. See [`LICENSE`](LICENSE).
