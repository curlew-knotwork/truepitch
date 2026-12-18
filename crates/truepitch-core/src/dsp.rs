use std::f64::consts::PI;
use std::sync::Arc;

use rustfft::{num_complex::Complex, Fft, FftPlanner};

use crate::{AnalyzerConfig, ScalaScale, TruePitchError};

mod fit;
mod numeric;
mod partials;
mod seed;
mod spectrum;
mod tuner;
mod types;

pub use fit::estimate_inharmonicity;
use fit::INHARMONICITY_MIN_PARTIALS;
use numeric::usize_to_f64;
use spectrum::Spectrum;
pub use tuner::evaluate_tuner;
pub use types::{FrameAnalysis, InharmonicityEstimate, PartialPeak, TunerReading};

/// Fewest partials a frame must yield, and fewest peaks a candidate must find
/// to be believed. Three is the smallest count that can show whether the
/// overtones follow a stiff string's curve.
const MIN_VALID_PARTIALS: usize = 3;

/// Zero-allocation (per-frame) DSP analyzer for partial extraction.
pub struct DspAnalyzer {
    config: AnalyzerConfig,
    fft: Arc<dyn Fft<f64>>,
    df_hz: f64,
    coherent_norm: f64,
    window: Box<[f64]>,
    fft_buffer: Box<[Complex<f64>]>,
    fft_scratch: Box<[Complex<f64>]>,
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

        let two_pi = 2.0 * PI;
        let mut window_vec = Vec::with_capacity(frame_size);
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
            window_vec.push(w);
        }

        if !window_sum.is_finite() || window_sum <= 0.0 {
            return Err(TruePitchError::InvalidConfig(
                "non-positive or non-finite Hann window sum",
            ));
        }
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
            window: window_vec.into_boxed_slice(),
            fft_buffer,
            fft_scratch,
            magnitude_spectrum,
        })
    }

    /// Returns the validated configuration used by this analyzer.
    pub fn config(&self) -> AnalyzerConfig {
        self.config
    }

    /// Processes a single PCM frame with zero heap allocations.
    pub fn extract_partials(
        &mut self,
        samples: &[f64],
        partials_out: &mut [PartialPeak],
    ) -> Result<FrameAnalysis, TruePitchError> {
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

    fn make_synthetic_partials(
        f0_hz: f64,
        inharmonicity_b: f64,
        harmonics: &[(usize, f64)],
    ) -> Result<Vec<PartialPeak>, Box<dyn std::error::Error>> {
        let mut peaks = Vec::with_capacity(harmonics.len());
        for &(h, amp) in harmonics {
            let h_u32 = u32::try_from(h)?;
            let h_f64 = f64::from(h_u32);
            let freq = f0_hz * h_f64 * (1.0 + inharmonicity_b * h_f64 * h_f64).sqrt();
            peaks.push(PartialPeak {
                harmonic_number: h,
                frequency_hz: freq,
                amplitude: amp,
            });
        }
        Ok(peaks)
    }

    #[test]
    fn recovers_exact_f0_and_inharmonicity_across_string_regimes() -> TestResult {
        let cases = [
            (82.41_f64, 0.0_f64),
            (110.0_f64, 0.00012_f64),
            (130.81_f64, 0.00045_f64),
            (261.63_f64, 0.0085_f64),
        ];

        for (true_f0, true_b) in cases {
            let partials = make_synthetic_partials(
                true_f0,
                true_b,
                &[
                    (1, 0.40),
                    (2, 0.30),
                    (3, 0.22),
                    (4, 0.15),
                    (5, 0.10),
                    (6, 0.06),
                ],
            )?;
            let est = estimate_inharmonicity(&partials)?;
            assert!((est.f0_hz - true_f0).abs() < 1e-10);
            assert!((est.inharmonicity_b - true_b).abs() < 1e-12);
            assert_eq!(est.partials_used, 6);
        }
        Ok(())
    }

    #[test]
    fn handles_non_contiguous_and_out_of_order_partials() -> TestResult {
        let true_f0 = 146.83_f64;
        let true_b = 0.00032_f64;
        let partials = make_synthetic_partials(
            true_f0,
            true_b,
            &[(5, 0.14), (2, 0.32), (7, 0.09), (3, 0.24)],
        )?;
        let est = estimate_inharmonicity(&partials)?;
        assert!((est.f0_hz - true_f0).abs() < 1e-10);
        assert!((est.inharmonicity_b - true_b).abs() < 1e-12);
        assert_eq!(est.partials_used, 4);
        Ok(())
    }

    #[test]
    fn clamps_tiny_negative_jitter_to_zero_and_rejects_unphysical_b() -> TestResult {
        let f0 = 110.0_f64;
        let tiny_neg_b = -2.5e-5_f64;
        let jitter_partials = make_synthetic_partials(
            f0,
            tiny_neg_b,
            &[(1, 0.35), (2, 0.25), (3, 0.18), (4, 0.12)],
        )?;
        let est = estimate_inharmonicity(&jitter_partials)?;
        assert_eq!(est.inharmonicity_b, 0.0);
        assert!((est.f0_hz - f0).abs() < 1e-3);

        let strong_neg_partials =
            make_synthetic_partials(f0, -0.002_f64, &[(1, 0.35), (2, 0.25), (3, 0.18)])?;
        assert!(matches!(
            estimate_inharmonicity(&strong_neg_partials),
            Err(TruePitchError::UnphysicalInharmonicity { .. })
        ));

        let excessive_b_partials =
            make_synthetic_partials(f0, 0.08_f64, &[(1, 0.35), (2, 0.25), (3, 0.18)])?;
        assert!(matches!(
            estimate_inharmonicity(&excessive_b_partials),
            Err(TruePitchError::UnphysicalInharmonicity { .. })
        ));
        Ok(())
    }

    #[test]
    fn rejects_insufficient_duplicate_or_non_finite_partials() -> TestResult {
        let too_few = make_synthetic_partials(110.0, 0.0002, &[(1, 0.3), (2, 0.2)])?;
        assert_eq!(
            estimate_inharmonicity(&too_few),
            Err(TruePitchError::InsufficientPartials {
                found: 2,
                required: 3,
            })
        );

        let duplicate_h = [
            PartialPeak {
                harmonic_number: 1,
                frequency_hz: 110.0,
                amplitude: 0.3,
            },
            PartialPeak {
                harmonic_number: 1,
                frequency_hz: 110.1,
                amplitude: 0.25,
            },
            PartialPeak {
                harmonic_number: 2,
                frequency_hz: 220.2,
                amplitude: 0.2,
            },
        ];
        assert_eq!(
            estimate_inharmonicity(&duplicate_h),
            Err(TruePitchError::InsufficientPartials {
                found: 2,
                required: 3,
            })
        );

        let non_finite = [
            PartialPeak {
                harmonic_number: 1,
                frequency_hz: 110.0,
                amplitude: 0.3,
            },
            PartialPeak {
                harmonic_number: 2,
                frequency_hz: f64::NAN,
                amplitude: 0.2,
            },
            PartialPeak {
                harmonic_number: 3,
                frequency_hz: 330.0,
                amplitude: 0.1,
            },
        ];
        assert_eq!(
            estimate_inharmonicity(&non_finite),
            Err(TruePitchError::NonFiniteInput)
        );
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

    #[test]
    fn evaluates_refined_f0_against_scala_scale() -> TestResult {
        let scl = "\
! 12-TET test scale\n12 TET\n12\n100.0\n200.0\n300.0\n400.0\n500.0\n600.0\n700.0\n800.0\n900.0\n1000.0\n1100.0\n2/1\n";
        let scale = ScalaScale::parse(scl)?;
        let est = InharmonicityEstimate {
            f0_hz: 440.0 * 2.0_f64.powf(15.0 / 1200.0),
            inharmonicity_b: 0.0002,
            partials_used: 5,
        };
        let reading = evaluate_tuner(est, &scale, 440.0)?;
        assert_eq!(reading.degree, 0);
        assert!((reading.target_hz - 440.0).abs() < 1e-9);
        assert!((reading.cents_offset - 15.0).abs() < 1e-9);
        assert_eq!(reading.partials_used, 5);
        Ok(())
    }
}
