# Background

A short map for readers new to tuning, string acoustics or audio code. It covers the words this project uses, the handful of ideas behind it, and where to read more. None of it is needed to run the app; the [README](README.md) does that.

## Terminology: music

- **Tuner:** a tool that listens to a note and tells you how far it is from the note you are aiming for, usually as a needle or a number of cents.
- **Pitch:** how high or low a note sounds. For a single steady note it is set by the fundamental.
- **Hertz (Hz):** vibrations per second. The A above middle C is 440 Hz.
- **Fundamental (f<sub>0</sub>):** the lowest and usually the main frequency of a note. When we say a string is "at 110 Hz" we mean its fundamental.
- **Octave:** the interval between a note and one with twice its frequency. 110 Hz, 220 Hz and 440 Hz are all the note A.
- **Semitone:** the smallest step in a standard piano scale. There are 12 in an octave.
- **Cent:** one hundredth of a semitone, so 1200 to the octave. Tuners show cents because the same number is the same musical distance at any pitch.
- **Interval:** the distance between two notes, such as a fifth or a major third. It is a ratio of frequencies, for example 3:2 for a pure fifth.
- **Tuning system (temperament):** a rule for choosing which frequencies the notes of a scale get. Different systems make different compromises.
- **12-TET (12-tone equal temperament):** the standard tuning of pianos and most guitars. The octave is divided into 12 equal semitones of 100 cents each.
- **Just intonation:** tuning intervals to simple whole-number ratios (3:2, 5:4) so they sound pure. Unlike 12-TET, it is not the same in every key.
- **Other tunings:** Pythagorean (built from stacked pure fifths), quarter-comma meantone (pure major thirds) and 19-TET (19 equal steps per octave) are among the scales in the app.
- **Microtonal:** using notes between the ones on a standard piano.
- **Scale degree:** a numbered step in a scale. Degree 0 is the root; in a 12-note scale, degrees 1 to 11 are the notes above it.
- **Root (reference pitch):** the frequency that degree 0 sits on. The app defaults to 440 Hz.

## Terminology: sound and signals

- **Partial, overtone, harmonic:** the separate frequencies a note is made of. The first partial is the fundamental. For an ideal string the n-th partial is exactly n times the fundamental, and it is then called a harmonic. This project says "partial" because real ones are not exact multiples.
- **Inharmonicity:** how far a string's partials stray from exact multiples of the fundamental. Stiffer strings stray more.
- **B (inharmonicity coefficient):** one number that describes that straying for a given string. `B = 0` is a perfect string; larger is stiffer.
- **Spectrum:** a chart of how much energy a sound has at each frequency. Partials show up as peaks.
- **FFT (fast Fourier transform):** the standard algorithm that turns a short stretch of audio into its spectrum.
- **Frame:** the chunk of audio analysed at one time. The app uses 16384 samples, about a third of a second at 48 kHz.
- **Sample rate:** how many audio measurements per second the sound card takes. 44100 and 48000 are common.
- **Bin:** one slot of the spectrum. Bin spacing is the sample rate divided by the frame size: 2.93 Hz at 48 kHz with 16384 samples.
- **Window (Hann):** a smooth fade-in and fade-out applied to a frame before the FFT, so that its hard edges do not smear the peaks.
- **Parabolic interpolation:** fitting a parabola through a peak and its two neighbours to place the peak between bins.
- **Harmonic product spectrum (HPS):** a way to find a rough pitch by scoring each candidate on how strong its multiples are. TruePitch uses a log-magnitude version that weights low multiples more.
- **Octave error (alias):** reading a note an octave, or a fifth, too high, because the upper partials are louder than the true fundamental.
- **Weak (or missing) fundamental:** a note whose fundamental is quiet or absent while its overtones are strong. Low guitar and bass strings and small speakers often do this. Listeners still hear the low pitch.
- **Noise floor, RMS and dBFS:** RMS is the average loudness of a frame. dBFS expresses it in decibels below the loudest possible signal, so quieter sounds have more negative numbers. Frames below the noise floor setting are ignored.

## Terminology: software

- **Rust:** the programming language the engine is written in. It is compiled, and checks memory use before the program runs.
- **WebAssembly (wasm):** a compact code format that browsers run at close to native speed. The Rust engine is compiled to it.
- **wasm-bindgen:** the tool that connects wasm to JavaScript. It generates the glue code, and `wasm-bindgen-cli` is the command that runs it.
- **AudioWorklet:** a browser feature that runs your code on the audio thread, in small blocks, so that processing keeps up with the microphone.
- **PWA (progressive web app):** a web page that can be installed and used like an app.
- **Service worker:** a script the browser keeps that can answer requests from a saved copy of the files. This is how the app starts without a network.
- **Offline-first:** the app works without a connection and does not send your audio anywhere.
- **Heap allocation:** asking the system for memory while the program runs. It can take an unpredictable time, which is why the per-frame code here does none.
- **Scala (`.scl`) file:** a plain-text format for a scale: a description, a count, then each note as a ratio (`3/2`) or in cents (`701.955`). The last entry is the period, usually `2/1`, the octave.
- **Crate:** a Rust package. `truepitch-core` is the engine; `truepitch-wasm` is its browser wrapper.
- **Pre-release:** a published version that the author does not yet consider ready to rely on.

## Concepts

- **A note is a stack of frequencies, not one.** A string vibrates in many ways at once. Each way is a partial, and together they give the instrument its tone. A tuner has to decide which of them is "the pitch".
- **The pitch you hear is the fundamental.** On a perfect string, every partial lands on a multiple of it, so measuring any partial and dividing gives the same answer.
- **Real strings are stiff, so partials come out sharp.** A stiff string resists bending, which raises its partials, more so the higher they are. The usual model is `f(n) = n × f0 × √(1 + B × n²)`.
- **The size of the effect.** With `B = 0.0004`, the 4th partial is about 5.5 cents above an exact multiple and the 8th is about 22 cents above. With `B = 0.001` the 8th is about 54 cents above. A tuner that assumes exact multiples, or follows an upper partial, will read sharp.
- **Struck and plucked strings do this; bowed strings mostly do not.** A bow forces the partials onto exact multiples. A plucked guitar string and a hammered piano string vibrate freely, so their stiffness shows.
- **Why piano tuners stretch.** Because the partials are sharp, an octave tuned to sound pure is slightly wider than 2:1 at the fundamentals. Tuners "stretch" octaves for this reason, and how much depends on each piano's `B`.
- **How TruePitch undoes it.** Squaring `f(n) / n` gives `f0² + f0² × B × n²`, which is a straight line against `n²`. A weighted line fit through the measured partials gives `f0` from the intercept and `B` from the slope divided by the intercept. The result is the pitch the string would have with no stiffness.
- **Equal temperament is a compromise.** In 12-TET the fifth is 700 cents and the major third is 400. The pure ratios are 3:2, which is 701.955 cents, and 5:4, which is 386.314. A guitar tuned to 12-TET is therefore deliberately a little off from the pure intervals.
- **A scale is just data.** A Scala file lists steps above the root. TruePitch folds a measured pitch into one period, finds the nearest step and reports the distance in cents. Any scale, such as 19-TET with steps of about 63 cents, works the same way as 12-TET.
- **Resolution against delay.** A longer frame gives finer bins but needs more sound before the first reading. At 16384 samples the bins are 2.93 Hz apart and a reading needs 0.34 seconds. Interpolation places a peak much more finely than the bin spacing.
- **Weak fundamentals fool simple detectors.** If the upper partials beat the fundamental, a naive search picks the octave above. TruePitch checks the candidates an octave and a fifth below and switches when the evidence supports it.
- **Real-time audio cannot stall.** The audio thread has to finish each block on time or you hear a glitch. That is why the code reuses its memory, and why a test counts allocations.
- **Know what has been measured.** The accuracy figures are from synthetic strings, where the right answer is known. Real recordings and noisy rooms are less well tested; see the limitations in the README.

## References

- **Wikipedia, [Musical tuning](https://en.wikipedia.org/wiki/Musical_tuning):** the overview of tuning systems, including [equal temperament](https://en.wikipedia.org/wiki/Equal_temperament) and [just intonation](https://en.wikipedia.org/wiki/Just_intonation).
- **Wikipedia, [Cent](https://en.wikipedia.org/wiki/Cent_(music)):** where the unit comes from and how it compares tuning systems.
- **Wikipedia, [Microtonal music](https://en.wikipedia.org/wiki/Microtonal_music):** music with notes outside the 12-note scale.
- **Wikipedia, [Harmonic series](https://en.wikipedia.org/wiki/Harmonic_series_(music)) and [Missing fundamental](https://en.wikipedia.org/wiki/Missing_fundamental):** partials, and why we hear a pitch whose fundamental is absent.
- **Wikipedia, [Inharmonicity](https://en.wikipedia.org/wiki/Inharmonicity):** the best short introduction to what this project measures, with a piano section and a guitar section.
- **Wikipedia, [Piano tuning](https://en.wikipedia.org/wiki/Piano_tuning):** why and how pianos are tuned with stretched octaves.
- **H. Fletcher, "Normal Vibration Frequencies of a Stiff Piano String", *Journal of the Acoustical Society of America* 36, 203–209 (1964), [doi:10.1121/1.1918933](https://doi.org/10.1121/1.1918933):** the classic paper on how stiffness shifts a string's partial frequencies. It writes the result relative to the measured first partial, `f(n) = n × f(1) × √((1 + B n²) / (1 + B))`. The form used here ([`SPEC.md`](SPEC.md) section 2.1), `n × f0 × √(1 + B n²)`, is the same model with `f0` as the ideal, stiffness-free fundamental, so `f(1) = f0 × √(1 + B)`.
- **F. Rigaud, B. David and L. Daudet, "A parametric model and estimation techniques for the inharmonicity and tuning of the piano", *JASA* 133(5), 3107–3118 (2013), [doi:10.1121/1.4799806](https://doi.org/10.1121/1.4799806):** estimating inharmonicity and tuning from piano recordings.
- **[The Scala home page](https://www.huygens-fokker.org/scala/) and its [`.scl` file format](https://www.huygens-fokker.org/scala/scl_format.html):** the scale format TruePitch reads, plus a large archive of scales.
- **Wikipedia, [Pitch detection algorithm](https://en.wikipedia.org/wiki/Pitch_detection_algorithm):** the families of method for finding a pitch, and their known failure modes such as octave errors.
- **Julius O. Smith III, [*Physical Audio Signal Processing*, dispersion filter design](https://ccrma.stanford.edu/~jos/pasp/Dispersion_Filter_Design_I.html):** states the `n × f0 × √(1 + B n²)` form used here and how `B` follows from a string's tension, length, radius and stiffness.
- **Julius O. Smith III, [*Spectral Audio Signal Processing*](https://ccrma.stanford.edu/~jos/sasp/) (W3K Publishing, 2011), free online:** the FFT, window functions such as Hann, interpolating spectral peaks and fundamental frequency estimation.
- **MDN, [AudioWorklet](https://developer.mozilla.org/en-US/docs/Web/API/AudioWorklet), [Service Worker API](https://developer.mozilla.org/en-US/docs/Web/API/Service_Worker_API) and [WebAssembly](https://developer.mozilla.org/en-US/docs/WebAssembly):** the browser features the app is built on.
