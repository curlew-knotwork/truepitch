//! The analyzer: owns the FFT plan, the window and every buffer, and runs one
//! frame through the stages in order.
//!
//! Everything that must be allocated is allocated once in `DspAnalyzer::new`.
//! After that a frame costs no heap allocation, which is what lets the analyzer
//! run on an audio thread (checked by `tests/zero_alloc.rs`). The maths of each
//! stage lives in its own file; this one only does the work that needs the
//! buffers (windowing, the transform) and calls the stages with a `Spectrum`.

use std::f64::consts::PI;
use std::sync::Arc;

use rustfft::{num_complex::Complex, Fft, FftPlanner};

use super::fit::{estimate_inharmonicity, INHARMONICITY_MIN_PARTIALS};
use super::numeric::usize_to_f64;
use super::spectrum::Spectrum;
use super::tuner::evaluate_tuner;
use super::types::{FrameAnalysis, InharmonicityEstimate, PartialPeak, TunerReading};
use super::{partials, seed};
use crate::{AnalyzerConfig, ScalaScale, TruePitchError};

/// Zero-allocation (per-frame) DSP analyzer for partial extraction.
pub struct DspAnalyzer {
    config: AnalyzerConfig,
    fft: Arc<dyn Fft<f64>>,
    /// Frequency step between FFT bins: `sample_rate_hz / frame_size`.
    df_hz: f64,
    /// Scale that makes a sine of amplitude `A` read `A` in its bin, whatever
    /// the window: `2 / sum(window)`.
    coherent_norm: f64,
    window: Box<[f64]>,
    /// The windowed frame, then its transform (the FFT runs in place).
    fft_buffer: Box<[Complex<f64>]>,
    fft_scratch: Box<[Complex<f64>]>,
    /// Linear magnitudes, DC to Nyquist. What the stages read.
    magnitude_spectrum: Box<[f64]>,
}

impl DspAnalyzer {
    /// Constructs a new `DspAnalyzer`, planning the FFT and allocating all buffers once.
    pub fn new(config: AnalyzerConfig) -> Result<Self, TruePitchError> {
        config.validate()?;

        let frame_size = config.frame_size;
        let frame_size_f64 = usize_to_f64(frame_size)?;
        let df_hz = config.sample_rate_hz / frame_size_f64;
        if !df_hz.is_finite() || df_hz <= 0.0 {
            return Err(TruePitchError::InvalidConfig(
                "non-positive or non-finite frequency bin spacing",
            ));
        }

        let mut planner = FftPlanner::<f64>::new();
        let fft = planner.plan_fft_forward(frame_size);
        let scratch_len = fft.get_inplace_scratch_len();

        let (window, window_sum) = hann_window(frame_size)?;
        let coherent_norm = 2.0 / window_sum;

        let nyquist_bins = frame_size / 2 + 1;
        let fft_buffer = vec![Complex::new(0.0, 0.0); frame_size].into_boxed_slice();
        let fft_scratch = vec![Complex::new(0.0, 0.0); scratch_len].into_boxed_slice();
        let magnitude_spectrum = vec![0.0_f64; nyquist_bins].into_boxed_slice();

        Ok(Self {
            config,
            fft,
            df_hz,
            coherent_norm,
            window,
            fft_buffer,
            fft_scratch,
            magnitude_spectrum,
        })
    }

    /// Returns the validated configuration used by this analyzer.
    pub fn config(&self) -> AnalyzerConfig {
        self.config
    }

    /// Runs the first two stages on one frame: window and transform it, find
    /// the fundamental, then collect the partials near its multiples.
    ///
    /// The partials are written to the front of `partials_out`, and the count
    /// is in the returned `FrameAnalysis`. Allocates nothing.
    ///
    /// # Errors
    ///
    /// - `FrameLengthMismatch`: `samples` is not `frame_size` long, or
    ///   `partials_out` is shorter than `max_partials`.
    /// - `NonFiniteInput`: a sample is `NaN` or infinite.
    /// - `SignalBelowNoiseFloor`: the frame is quieter than `noise_floor_db`.
    ///   Normal between notes; skip the frame.
    /// - `InsufficientPartials`: no usable fundamental in range, or fewer than
    ///   three peaks near its multiples.
    pub fn extract_partials(
        &mut self,
        samples: &[f64],
        partials_out: &mut [PartialPeak],
    ) -> Result<FrameAnalysis, TruePitchError> {
        self.check_lengths(samples, partials_out)?;
        let rms_db = self.window_and_measure(samples)?;
        self.transform()?;

        // From here on the stages only read the spectrum, so they get a view of it.
        let spectrum = Spectrum::new(
            &self.magnitude_spectrum,
            self.df_hz,
            0.5 * self.config.sample_rate_hz,
        )?;

        // Stage 1: where is the fundamental, roughly? Stage 2: find a peak at each multiple.
        let f0_seed_hz = seed::find_f0_seed(&spectrum, &self.config)?;
        let partial_count = partials::collect_partials(
            &spectrum,
            f0_seed_hz,
            self.config.max_partials,
            partials_out,
        )?;

        Ok(FrameAnalysis {
            rms_db,
            f0_seed_hz,
            partial_count,
        })
    }

    /// Extracts partials and estimates refined `f0` and inharmonicity `B` in one zero-allocation pass.
    pub fn analyze_frame(
        &mut self,
        samples: &[f64],
        partials_out: &mut [PartialPeak],
    ) -> Result<(FrameAnalysis, InharmonicityEstimate), TruePitchError> {
        let analysis = self.extract_partials(samples, partials_out)?;
        let active_partials = partials_out.get(..analysis.partial_count).ok_or(
            TruePitchError::InsufficientPartials {
                found: 0,
                required: INHARMONICITY_MIN_PARTIALS,
            },
        )?;
        let estimate = estimate_inharmonicity(active_partials)?;
        Ok((analysis, estimate))
    }

    /// Runs frame extraction, inharmonicity estimation, and `ScalaScale` evaluation with zero heap allocations.
    pub fn analyze_and_tune(
        &mut self,
        samples: &[f64],
        partials_out: &mut [PartialPeak],
        scale: &ScalaScale,
        root_hz: f64,
    ) -> Result<(FrameAnalysis, TunerReading), TruePitchError> {
        let (analysis, estimate) = self.analyze_frame(samples, partials_out)?;
        let reading = evaluate_tuner(estimate, scale, root_hz)?;
        Ok((analysis, reading))
    }

    fn check_lengths(
        &self,
        samples: &[f64],
        partials_out: &[PartialPeak],
    ) -> Result<(), TruePitchError> {
        if samples.len() != self.config.frame_size {
            return Err(TruePitchError::FrameLengthMismatch {
                expected: self.config.frame_size,
                actual: samples.len(),
            });
        }
        if partials_out.len() < self.config.max_partials {
            return Err(TruePitchError::FrameLengthMismatch {
                expected: self.config.max_partials,
                actual: partials_out.len(),
            });
        }
        Ok(())
    }

    /// Multiplies `samples` by the window into the FFT buffer and returns the
    /// frame's level in dBFS.
    ///
    /// Every sample is checked for finiteness in the same pass. A frame under
    /// the noise floor is refused here, before any FFT work is spent on it.
    fn window_and_measure(&mut self, samples: &[f64]) -> Result<f64, TruePitchError> {
        let mut sum_sq = 0.0_f64;
        for ((sample, w), slot) in samples
            .iter()
            .zip(self.window.iter())
            .zip(self.fft_buffer.iter_mut())
        {
            if !sample.is_finite() {
                return Err(TruePitchError::NonFiniteInput);
            }
            sum_sq += sample * sample;
            *slot = Complex::new(sample * w, 0.0);
        }

        let frame_len_f64 = usize_to_f64(self.config.frame_size)?;
        let rms = (sum_sq / frame_len_f64).sqrt();
        if !rms.is_finite() || rms <= 0.0 {
            return Err(TruePitchError::SignalBelowNoiseFloor {
                rms_db: f64::NEG_INFINITY,
                floor_db: self.config.noise_floor_db,
            });
        }

        let rms_db = 20.0 * rms.log10();
        if !rms_db.is_finite() || rms_db < self.config.noise_floor_db {
            return Err(TruePitchError::SignalBelowNoiseFloor {
                rms_db,
                floor_db: self.config.noise_floor_db,
            });
        }
        Ok(rms_db)
    }

    /// Runs the FFT on the windowed frame and fills `magnitude_spectrum` with
    /// linear, window-compensated magnitudes from DC to Nyquist.
    ///
    /// DC and Nyquist have no mirror image in the transform, so they get half
    /// the scale of the other bins.
    fn transform(&mut self) -> Result<(), TruePitchError> {
        self.fft
            .process_with_scratch(&mut self.fft_buffer, &mut self.fft_scratch);

        let nyquist_idx = self.config.frame_size / 2;
        let spec_len = self.magnitude_spectrum.len();
        if spec_len != nyquist_idx + 1 {
            return Err(TruePitchError::InvalidConfig(
                "magnitude spectrum length does not match Nyquist bin count",
            ));
        }

        for (idx, (bin_complex, mag_slot)) in self
            .fft_buffer
            .iter()
            .take(spec_len)
            .zip(self.magnitude_spectrum.iter_mut())
            .enumerate()
        {
            let raw_mag = bin_complex.norm();
            if !raw_mag.is_finite() {
                return Err(TruePitchError::NonFiniteInput);
            }
            let scale = if idx == 0 || idx == nyquist_idx {
                0.5 * self.coherent_norm
            } else {
                self.coherent_norm
            };
            let scaled = raw_mag * scale;
            if !scaled.is_finite() {
                return Err(TruePitchError::NonFiniteInput);
            }
            *mag_slot = scaled;
        }
        Ok(())
    }
}

/// A periodic Hann window of `frame_size` points, and the sum of its values.
///
/// Periodic means the denominator is `frame_size`, not `frame_size - 1`: the
/// window is for spectral analysis, where it is treated as one cycle of a
/// repeating signal. (A symmetric window is the choice for filter design.)
fn hann_window(frame_size: usize) -> Result<(Box<[f64]>, f64), TruePitchError> {
    let frame_size_f64 = usize_to_f64(frame_size)?;
    let two_pi = 2.0 * PI;
    let mut window = Vec::with_capacity(frame_size);
    let mut window_sum = 0.0_f64;

    for n in 0..frame_size {
        let n_f64 = usize_to_f64(n)?;
        let w = 0.5 * (1.0 - (two_pi * n_f64 / frame_size_f64).cos());
        if !w.is_finite() {
            return Err(TruePitchError::InvalidConfig(
                "non-finite Hann window coefficient",
            ));
        }
        window_sum += w;
        window.push(w);
    }

    if !window_sum.is_finite() || window_sum <= 0.0 {
        return Err(TruePitchError::InvalidConfig(
            "non-positive or non-finite Hann window sum",
        ));
    }
    Ok((window.into_boxed_slice(), window_sum))
}

#[cfg(test)]
mod tests {
    use std::f64::consts::PI;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn test_config() -> AnalyzerConfig {
        AnalyzerConfig {
            sample_rate_hz: 44100.0,
            frame_size: 4096,
            min_freq_hz: 50.0,
            max_freq_hz: 500.0,
            max_partials: 8,
            noise_floor_db: -60.0,
        }
    }

    /// The setup the web app uses: 48 kHz, 16384-sample frames, down to 28 Hz.
    fn low_string_config() -> AnalyzerConfig {
        AnalyzerConfig {
            sample_rate_hz: 48000.0,
            frame_size: 16384,
            min_freq_hz: 28.0,
            max_freq_hz: 1500.0,
            max_partials: 8,
            noise_floor_db: -65.0,
        }
    }

    fn empty_partials(len: usize) -> Vec<PartialPeak> {
        vec![
            PartialPeak {
                harmonic_number: 0,
                frequency_hz: 0.0,
                amplitude: 0.0,
            };
            len
        ]
    }

    fn fill_harmonic_signal(
        out: &mut [f64],
        sample_rate_hz: f64,
        f0_hz: f64,
        inharmonicity_b: f64,
        fundamental_amp: f64,
        harmonic_amps: &[f64],
    ) -> TestResult {
        for (n, sample) in out.iter_mut().enumerate() {
            let n_u32 = u32::try_from(n)?;
            let t = f64::from(n_u32) / sample_rate_hz;
            let f1 = f0_hz * (1.0 + inharmonicity_b).sqrt();
            let mut acc = fundamental_amp * (2.0 * PI * f1 * t).sin();

            for (idx, &amp) in harmonic_amps.iter().enumerate() {
                let h_num = idx.saturating_add(2);
                let h_u32 = u32::try_from(h_num)?;
                let h_f64 = f64::from(h_u32);
                let fh = f0_hz * h_f64 * (1.0 + inharmonicity_b * h_f64 * h_f64).sqrt();
                acc += amp * (2.0 * PI * fh * t).sin();
            }

            *sample = acc;
        }
        Ok(())
    }

    #[test]
    fn rejects_mismatched_lengths() -> TestResult {
        let cfg = test_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;

        let short_samples = vec![0.0_f64; cfg.frame_size.saturating_sub(1)];
        let mut out = empty_partials(cfg.max_partials);
        assert_eq!(
            analyzer.extract_partials(&short_samples, &mut out),
            Err(TruePitchError::FrameLengthMismatch {
                expected: cfg.frame_size,
                actual: cfg.frame_size.saturating_sub(1),
            })
        );

        let valid_samples = vec![0.1_f64; cfg.frame_size];
        let mut small_out = empty_partials(cfg.max_partials.saturating_sub(1));
        assert_eq!(
            analyzer.extract_partials(&valid_samples, &mut small_out),
            Err(TruePitchError::FrameLengthMismatch {
                expected: cfg.max_partials,
                actual: cfg.max_partials.saturating_sub(1),
            })
        );
        Ok(())
    }

    #[test]
    fn rejects_non_finite_samples() -> TestResult {
        let cfg = test_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;

        let mut samples = vec![0.1_f64; cfg.frame_size];
        let slot = samples.get_mut(123).ok_or("missing sample index")?;
        *slot = f64::NAN;

        let mut out = empty_partials(cfg.max_partials);
        assert_eq!(
            analyzer.extract_partials(&samples, &mut out),
            Err(TruePitchError::NonFiniteInput)
        );
        Ok(())
    }

    #[test]
    fn rejects_silence_and_below_noise_floor() -> TestResult {
        let cfg = test_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;

        let silence = vec![0.0_f64; cfg.frame_size];
        let mut out = empty_partials(cfg.max_partials);
        assert_eq!(
            analyzer.extract_partials(&silence, &mut out),
            Err(TruePitchError::SignalBelowNoiseFloor {
                rms_db: f64::NEG_INFINITY,
                floor_db: cfg.noise_floor_db,
            })
        );

        let quiet = vec![1e-4_f64; cfg.frame_size];
        let res = analyzer.extract_partials(&quiet, &mut out);
        assert!(matches!(
            res,
            Err(TruePitchError::SignalBelowNoiseFloor { .. })
        ));
        Ok(())
    }

    #[test]
    fn extracts_harmonic_series_and_f0_seed() -> TestResult {
        let cfg = test_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;

        let f0 = 110.0_f64;
        let mut samples = vec![0.0_f64; cfg.frame_size];
        fill_harmonic_signal(
            &mut samples,
            cfg.sample_rate_hz,
            f0,
            0.0,
            0.35,
            &[0.20, 0.12, 0.08],
        )?;

        let mut out = empty_partials(cfg.max_partials);
        let analysis = analyzer.extract_partials(&samples, &mut out)?;
        assert!((analysis.f0_seed_hz - f0).abs() < 5.5);
        assert!(analysis.partial_count >= 4);

        let first = out.first().ok_or("expected at least one partial")?;
        assert_eq!(first.harmonic_number, 1);
        assert!((first.frequency_hz - f0).abs() < 5.5);
        Ok(())
    }

    #[test]
    fn resists_octave_jump_when_fundamental_is_weak() -> TestResult {
        let cfg = test_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;

        let f0 = 110.0_f64;
        let mut samples = vec![0.0_f64; cfg.frame_size];
        fill_harmonic_signal(
            &mut samples,
            cfg.sample_rate_hz,
            f0,
            0.0,
            0.02,
            &[0.30, 0.25, 0.18],
        )?;

        let mut out = empty_partials(cfg.max_partials);
        let analysis = analyzer.extract_partials(&samples, &mut out)?;
        assert!((analysis.f0_seed_hz - f0).abs() < 5.5);
        Ok(())
    }

    #[test]
    fn recovers_low_guitar_f2_when_fundamental_is_heavily_attenuated() -> TestResult {
        let cfg = low_string_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;
        let f0 = 87.31_f64;
        let b = 0.0003_f64;
        let mut samples = vec![0.0_f64; cfg.frame_size];
        fill_harmonic_signal(
            &mut samples,
            cfg.sample_rate_hz,
            f0,
            b,
            0.005,
            &[
                0.28, 0.24, 0.20, 0.16, 0.14, 0.12, 0.10, 0.08, 0.06, 0.05, 0.04,
            ],
        )?;

        let mut out = empty_partials(cfg.max_partials);
        let (_analysis, est) = analyzer.analyze_frame(&samples, &mut out)?;
        assert!(
            (est.f0_hz - f0).abs() < 1.0,
            "expected ~{f0} Hz, got {} Hz",
            est.f0_hz
        );
        Ok(())
    }

    #[test]
    fn recovers_low_bass_f1_when_h1_and_h2_are_rolled_off() -> TestResult {
        let cfg = low_string_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;
        let f0 = 43.65_f64;
        let b = 0.0002_f64;
        let mut samples = vec![0.0_f64; cfg.frame_size];
        fill_harmonic_signal(
            &mut samples,
            cfg.sample_rate_hz,
            f0,
            b,
            0.001,
            &[0.003, 0.22, 0.25, 0.20, 0.16, 0.12, 0.09, 0.07, 0.05],
        )?;

        let mut out = empty_partials(cfg.max_partials);
        let (_analysis, est) = analyzer.analyze_frame(&samples, &mut out)?;
        assert!(
            (est.f0_hz - f0).abs() < 1.0,
            "expected ~{f0} Hz, got {} Hz",
            est.f0_hz
        );
        Ok(())
    }

    #[test]
    fn does_not_drop_octave_on_clean_f3_signal() -> TestResult {
        let cfg = low_string_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;
        let f0 = 174.61_f64;
        let b = 0.0003_f64;
        let mut samples = vec![0.0_f64; cfg.frame_size];
        fill_harmonic_signal(
            &mut samples,
            cfg.sample_rate_hz,
            f0,
            b,
            0.30,
            &[0.24, 0.18, 0.14, 0.10, 0.07],
        )?;

        let mut out = empty_partials(cfg.max_partials);
        let (_analysis, est) = analyzer.analyze_frame(&samples, &mut out)?;
        assert!(
            (est.f0_hz - f0).abs() < 0.5,
            "expected ~{f0} Hz, got {} Hz",
            est.f0_hz
        );
        Ok(())
    }

    #[test]
    fn recovers_low_bass_f1_when_fundamental_is_heavily_attenuated() -> TestResult {
        let cfg = low_string_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;
        let f0 = 43.65_f64;
        let b = 0.0002_f64;
        let mut samples = vec![0.0_f64; cfg.frame_size];
        fill_harmonic_signal(
            &mut samples,
            cfg.sample_rate_hz,
            f0,
            b,
            0.002,
            &[0.03, 0.22, 0.25, 0.20, 0.16, 0.12, 0.09, 0.07, 0.05],
        )?;

        let mut out = empty_partials(cfg.max_partials);
        let (_analysis, est) = analyzer.analyze_frame(&samples, &mut out)?;
        assert!(
            (est.f0_hz - f0).abs() < 1.0,
            "expected ~{f0} Hz, got {} Hz",
            est.f0_hz
        );
        Ok(())
    }

    #[test]
    fn extracts_inharmonic_string_partials() -> TestResult {
        let cfg = test_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;

        let f0 = 130.81_f64;
        let b = 0.0004_f64;
        let mut samples = vec![0.0_f64; cfg.frame_size];
        fill_harmonic_signal(
            &mut samples,
            cfg.sample_rate_hz,
            f0,
            b,
            0.30,
            &[0.22, 0.16, 0.12, 0.09],
        )?;

        let mut out = empty_partials(cfg.max_partials);
        let analysis = analyzer.extract_partials(&samples, &mut out)?;
        assert!(analysis.partial_count >= 3);
        Ok(())
    }

    #[test]
    fn rejects_flat_white_like_signal_with_insufficient_partials() -> TestResult {
        let cfg = test_config();
        let mut analyzer = DspAnalyzer::new(cfg)?;

        let bits = 21_u32;
        let mask = (1_u64 << bits) - 1;
        let denom = f64::from(1_u32 << bits);
        let mut state: u64 = 0x1234_5678_9ABC_DEF0;
        let mut noise = vec![0.0_f64; cfg.frame_size];
        for slot in noise.iter_mut() {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            let masked = (state >> 11) & mask;
            let shifted = u32::try_from(masked)?;
            let norm = (f64::from(shifted) / denom) * 2.0 - 1.0;
            *slot = norm * 0.15;
        }

        let mut out = empty_partials(cfg.max_partials);
        let res = analyzer.extract_partials(&noise, &mut out);
        assert!(matches!(
            res,
            Err(TruePitchError::InsufficientPartials { .. })
        ));
        Ok(())
    }

    #[test]
    fn analyze_frame_end_to_end_estimates_stiff_string() -> TestResult {
        let cfg = AnalyzerConfig {
            sample_rate_hz: 48000.0,
            frame_size: 8192,
            min_freq_hz: 50.0,
            max_freq_hz: 500.0,
            max_partials: 8,
            noise_floor_db: -60.0,
        };
        let mut analyzer = DspAnalyzer::new(cfg)?;

        let true_f0 = 110.0_f64;
        let true_b = 0.0005_f64;
        let mut samples = vec![0.0_f64; cfg.frame_size];
        fill_harmonic_signal(
            &mut samples,
            cfg.sample_rate_hz,
            true_f0,
            true_b,
            0.32,
            &[0.24, 0.18, 0.14, 0.10, 0.07],
        )?;

        let mut partials_out = empty_partials(cfg.max_partials);
        let (frame, est) = analyzer.analyze_frame(&samples, &mut partials_out)?;
        assert!(frame.partial_count >= 5);
        assert!((est.f0_hz - true_f0).abs() < 1.0);
        assert!(est.inharmonicity_b > 0.0001 && est.inharmonicity_b < 0.0015);
        Ok(())
    }
}
