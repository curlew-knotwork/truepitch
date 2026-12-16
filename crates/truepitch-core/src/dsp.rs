use std::f64::consts::PI;
use std::sync::Arc;

use rustfft::{num_complex::Complex, Fft, FftPlanner};

use crate::{AnalyzerConfig, ScalaScale, ScaleMatch, TruePitchError};

const HPS_MAX_HARMONICS: usize = 6;
/// Added to every magnitude before `ln`, so an empty bin scores a large
/// negative number instead of `-inf`.
const HPS_MAG_FLOOR: f64 = 1e-6;
const PARTIAL_WINDOW_FRACTION: f64 = 0.03;
const PARTIAL_MIN_HALF_BINS: usize = 2;
const MIN_VALID_PARTIALS: usize = 3;
const PEAK_NOISE_MULTIPLIER: f64 = 2.0;
const CONCAVITY_EPSILON: f64 = 1e-15;
const INHARMONICITY_MIN_PARTIALS: usize = 3;
const INHARMONICITY_NEG_JITTER_TOL: f64 = -1e-4;
const INHARMONICITY_MAX_B: f64 = 0.05;
const REGRESSION_DENOM_EPSILON: f64 = 1e-12;

// Alias guard (see `DspAnalyzer::disambiguate_f0_seed`).

/// Subharmonic divisors tried for a suspect seed, in order: octave, fifth,
/// twelfth, double octave.
const ALIAS_DIVISORS: [f64; 4] = [2.0, 1.5, 3.0, 4.0];
/// Replacements allowed per frame. Two cover a double-octave alias (`4x` is
/// `2x` of `2x`).
const ALIAS_MAX_STEPS: usize = 2;
/// A peak counts as "off-multiple" when it is further than this fraction of
/// the current seed from every integer multiple of that seed. Such a peak
/// proves the current seed cannot be the whole story.
const ALIAS_OFF_MULTIPLE_TOLERANCE: f64 = 0.08;
/// The candidate needs at least this many off-multiple peaks.
const ALIAS_MIN_OFF_MULTIPLE_PEAKS: usize = 2;
/// The candidate may find at most this many fewer peaks than the current seed.
const ALIAS_MAX_PEAK_DEFICIT: usize = 1;
/// The candidate's off-multiple peaks must carry at least this share of the
/// current seed's total peak amplitude.
const ALIAS_MIN_AMPLITUDE_SHARE: f64 = 0.15;
/// The refined `f0` comes from the strongest peak among harmonics 1 to this.
const ALIAS_REFINE_MAX_HARMONIC: usize = 3;

/// Extracted spectral partial peak on a single frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartialPeak {
    /// 1-based partial/harmonic index (`1..=config.max_partials`).
    pub harmonic_number: usize,
    /// Parabolically interpolated peak frequency in Hz.
    pub frequency_hz: f64,
    /// Window-compensated linear spectral magnitude at the peak bin.
    pub amplitude: f64,
}

/// Summary metrics and partial count returned for a processed frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameAnalysis {
    /// Root-mean-square frame level in dBFS.
    pub rms_db: f64,
    /// Initial fundamental frequency seed from log-magnitude HPS in Hz.
    pub f0_seed_hz: f64,
    /// Number of valid peaks written to the caller's `partials_out` slice.
    pub partial_count: usize,
}

/// Refined fundamental frequency and string inharmonicity coefficient `B`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InharmonicityEstimate {
    /// Refined fundamental frequency `f0` in Hz.
    pub f0_hz: f64,
    /// Dimensionless string stiffness inharmonicity coefficient `B` (`>= 0.0`).
    pub inharmonicity_b: f64,
    /// Number of valid positive-amplitude partials included in the regression.
    pub partials_used: usize,
}

/// Unified refined pitch, string inharmonicity, and scale evaluation result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TunerReading {
    /// Refined fundamental frequency `f0` in Hz.
    pub f0_hz: f64,
    /// Estimated string stiffness coefficient `B` (`>= 0.0`).
    pub inharmonicity_b: f64,
    /// Number of partials included in the inharmonicity regression.
    pub partials_used: usize,
    /// Matched scale degree index (`0` denotes root / period wrap).
    pub degree: usize,
    /// Target pitch frequency in Hz for the matched scale degree.
    pub target_hz: f64,
    /// Signed pitch deviation in cents relative to `target_hz`.
    pub cents_offset: f64,
}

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

/// What the peaks found at the multiples of one candidate seed say about it.
struct SeedEvidence {
    /// Peaks found at the candidate's multiples.
    peaks: usize,
    /// Peaks that lie away from every multiple of the seed being replaced.
    off_multiple_peaks: usize,
    /// Summed amplitude of all peaks found.
    total_amplitude: f64,
    /// Summed amplitude of the off-multiple peaks.
    off_multiple_amplitude: f64,
    /// `f0` implied by the strongest of the first few peaks, if any was found.
    refined_f0_hz: Option<f64>,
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

        let raw_seed_hz = self.estimate_f0_seed_hps(nyquist_idx)?;

        let interior_count = nyquist_idx.saturating_sub(1);
        let interior_sum: f64 = self
            .magnitude_spectrum
            .get(1..nyquist_idx)
            .map_or(0.0, |slice| slice.iter().copied().sum());
        let mean_mag = if interior_count > 0 {
            interior_sum / usize_to_f64(interior_count)?
        } else {
            0.0
        };
        let peak_threshold = (PEAK_NOISE_MULTIPLIER * mean_mag).max(f64::MIN_POSITIVE);

        let nyquist_freq_hz = 0.5 * self.config.sample_rate_hz;
        let max_search_bin = nyquist_idx.saturating_sub(1);
        let f0_seed_hz = self.disambiguate_f0_seed(
            raw_seed_hz,
            max_search_bin,
            nyquist_freq_hz,
            peak_threshold,
        )?;
        let mut partial_count = 0_usize;

        for h in 1..=self.config.max_partials {
            if partial_count >= partials_out.len() {
                break;
            }
            let h_f64 = usize_to_f64(h)?;
            let f_pred = h_f64 * f0_seed_hz;
            if !f_pred.is_finite() || f_pred >= nyquist_freq_hz - self.df_hz {
                break;
            }

            if let Some((freq_hz, amplitude)) =
                self.find_harmonic_peak(f_pred, max_search_bin, peak_threshold)?
            {
                if let Some(out_slot) = partials_out.get_mut(partial_count) {
                    *out_slot = PartialPeak {
                        harmonic_number: h,
                        frequency_hz: freq_hz,
                        amplitude,
                    };
                    partial_count = partial_count.saturating_add(1);
                }
            }
        }

        if partial_count < MIN_VALID_PARTIALS {
            return Err(TruePitchError::InsufficientPartials {
                found: partial_count,
                required: MIN_VALID_PARTIALS,
            });
        }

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

    fn estimate_f0_seed_hps(&self, nyquist_idx: usize) -> Result<f64, TruePitchError> {
        let max_candidate_bin = nyquist_idx.saturating_sub(1);
        if max_candidate_bin < 1 {
            return Err(TruePitchError::InsufficientPartials {
                found: 0,
                required: MIN_VALID_PARTIALS,
            });
        }

        let min_bin_raw = (self.config.min_freq_hz / self.df_hz).ceil();
        let max_bin_raw = (self.config.max_freq_hz / self.df_hz).floor();
        if !min_bin_raw.is_finite() || !max_bin_raw.is_finite() {
            return Err(TruePitchError::InsufficientPartials {
                found: 0,
                required: MIN_VALID_PARTIALS,
            });
        }

        let min_bin = rounded_nonneg_to_usize(min_bin_raw)?.max(1);
        let max_bin = rounded_nonneg_to_usize(max_bin_raw)?.min(max_candidate_bin);
        if min_bin > max_bin {
            return Err(TruePitchError::InsufficientPartials {
                found: 0,
                required: MIN_VALID_PARTIALS,
            });
        }

        let h_cap = self.config.max_partials.min(HPS_MAX_HARMONICS);
        let mut best_bin: Option<usize> = None;
        let mut best_score = f64::NEG_INFINITY;

        for k in min_bin..=max_bin {
            let max_harmonics_by_nyquist = max_candidate_bin / k;
            let harmonics_used = h_cap.min(max_harmonics_by_nyquist);
            if harmonics_used < 2 {
                continue;
            }

            let mut weighted_log_sum = 0.0_f64;
            let mut weight_sum = 0.0_f64;
            let mut valid = true;
            for h in 1..=harmonics_used {
                let Some(bin_idx) = k.checked_mul(h) else {
                    valid = false;
                    break;
                };
                let Some(&mag) = self.magnitude_spectrum.get(bin_idx) else {
                    valid = false;
                    break;
                };
                let h_f64 = usize_to_f64(h)?;
                let weight = 1.0 / h_f64;
                let term = (mag + HPS_MAG_FLOOR).ln();
                if !term.is_finite() {
                    valid = false;
                    break;
                }
                weighted_log_sum += weight * term;
                weight_sum += weight;
            }

            if !valid || weight_sum <= 0.0 {
                continue;
            }

            let score = weighted_log_sum / weight_sum;

            if score > best_score {
                best_score = score;
                best_bin = Some(k);
            }
        }

        let seed_bin = best_bin.ok_or(TruePitchError::InsufficientPartials {
            found: 0,
            required: MIN_VALID_PARTIALS,
        })?;
        if !best_score.is_finite() {
            return Err(TruePitchError::InsufficientPartials {
                found: 0,
                required: MIN_VALID_PARTIALS,
            });
        }

        let delta = parabolic_delta(&self.magnitude_spectrum, seed_bin);
        let seed_bin_f64 = usize_to_f64(seed_bin)?;
        let f0_seed_hz = (seed_bin_f64 + delta) * self.df_hz;

        if !f0_seed_hz.is_finite()
            || f0_seed_hz < self.config.min_freq_hz
            || f0_seed_hz > self.config.max_freq_hz
        {
            return Err(TruePitchError::InsufficientPartials {
                found: 0,
                required: MIN_VALID_PARTIALS,
            });
        }

        Ok(f0_seed_hz)
    }

    fn find_harmonic_peak(
        &self,
        f_pred: f64,
        max_search_bin: usize,
        peak_threshold: f64,
    ) -> Result<Option<(f64, f64)>, TruePitchError> {
        let half_width_hz = PARTIAL_WINDOW_FRACTION * f_pred;
        let half_bins_est = rounded_nonneg_to_usize(half_width_hz / self.df_hz)?;
        let half_bins = half_bins_est.max(PARTIAL_MIN_HALF_BINS);

        let center_bin_est = rounded_nonneg_to_usize(f_pred / self.df_hz)?;
        let center_bin = center_bin_est.clamp(1, max_search_bin);

        let k_start = center_bin.saturating_sub(half_bins).max(1);
        let k_end = center_bin.saturating_add(half_bins).min(max_search_bin);
        if k_start > k_end {
            return Ok(None);
        }

        let Some(peak_bin) = self.find_best_local_peak(k_start, k_end, peak_threshold) else {
            return Ok(None);
        };

        let delta = parabolic_delta(&self.magnitude_spectrum, peak_bin);
        let peak_bin_f64 = usize_to_f64(peak_bin)?;
        let freq_hz = (peak_bin_f64 + delta) * self.df_hz;
        let amplitude = self
            .magnitude_spectrum
            .get(peak_bin)
            .copied()
            .unwrap_or(0.0);

        if freq_hz.is_finite() && freq_hz > 0.0 && amplitude.is_finite() {
            Ok(Some((freq_hz, amplitude)))
        } else {
            Ok(None)
        }
    }

    /// Looks for partial peaks at the multiples of `candidate_hz` and records
    /// how well they fit. `reference_hz` is the seed the candidate would
    /// replace; peaks are judged against its multiples.
    fn gather_seed_evidence(
        &self,
        candidate_hz: f64,
        reference_hz: f64,
        max_search_bin: usize,
        nyquist_freq_hz: f64,
        peak_threshold: f64,
    ) -> Result<SeedEvidence, TruePitchError> {
        let mut evidence = SeedEvidence {
            peaks: 0,
            off_multiple_peaks: 0,
            total_amplitude: 0.0,
            off_multiple_amplitude: 0.0,
            refined_f0_hz: None,
        };
        let mut strongest_low_amplitude = 0.0_f64;

        for h in 1..=self.config.max_partials {
            let h_f64 = usize_to_f64(h)?;
            let predicted_hz = h_f64 * candidate_hz;
            if !predicted_hz.is_finite() || predicted_hz >= nyquist_freq_hz - self.df_hz {
                break;
            }

            let Some((freq_hz, amplitude)) =
                self.find_harmonic_peak(predicted_hz, max_search_bin, peak_threshold)?
            else {
                continue;
            };

            evidence.peaks = evidence.peaks.saturating_add(1);
            evidence.total_amplitude += amplitude;

            if h <= ALIAS_REFINE_MAX_HARMONIC && amplitude > strongest_low_amplitude {
                strongest_low_amplitude = amplitude;
                evidence.refined_f0_hz = Some(freq_hz / h_f64);
            }

            let multiples_of_reference = freq_hz / reference_hz;
            let distance = (multiples_of_reference - multiples_of_reference.round()).abs();
            if distance > ALIAS_OFF_MULTIPLE_TOLERANCE {
                evidence.off_multiple_peaks = evidence.off_multiple_peaks.saturating_add(1);
                evidence.off_multiple_amplitude += amplitude;
            }
        }

        Ok(evidence)
    }

    /// Corrects a seed that landed on an alias of the true fundamental.
    ///
    /// A weak fundamental (a small guitar body or microphone barely carries
    /// the lowest notes) lets the upper partials win the HPS vote, so the seed
    /// comes out an octave (`2x`, `4x`) or a fifth (`1.5x`, `3x`) too high.
    /// There is no frequency limit: any note with a weak fundamental is fixed.
    ///
    /// Each pass tries the divisors in order and takes the first candidate
    /// that explains the spectrum at least as well as the current seed, and
    /// does so with partials the current seed cannot account for. Two passes
    /// cover the worst case (`4x` is `2x` of `2x`).
    fn disambiguate_f0_seed(
        &self,
        initial_seed_hz: f64,
        max_search_bin: usize,
        nyquist_freq_hz: f64,
        peak_threshold: f64,
    ) -> Result<f64, TruePitchError> {
        let mut seed_hz = initial_seed_hz;
        let mut current = self.gather_seed_evidence(
            seed_hz,
            seed_hz,
            max_search_bin,
            nyquist_freq_hz,
            peak_threshold,
        )?;

        for _ in 0..ALIAS_MAX_STEPS {
            let mut replaced = false;

            for divisor in ALIAS_DIVISORS {
                let candidate_hz = seed_hz / divisor;
                if !candidate_hz.is_finite() || candidate_hz < self.config.min_freq_hz {
                    continue;
                }

                let candidate = self.gather_seed_evidence(
                    candidate_hz,
                    seed_hz,
                    max_search_bin,
                    nyquist_freq_hz,
                    peak_threshold,
                )?;

                let explains_enough = candidate.peaks >= MIN_VALID_PARTIALS
                    && candidate.peaks.saturating_add(ALIAS_MAX_PEAK_DEFICIT) >= current.peaks;
                let has_new_evidence = candidate.off_multiple_peaks >= ALIAS_MIN_OFF_MULTIPLE_PEAKS
                    && candidate.off_multiple_amplitude
                        >= ALIAS_MIN_AMPLITUDE_SHARE * current.total_amplitude;
                if !(explains_enough && has_new_evidence) {
                    continue;
                }

                seed_hz = candidate
                    .refined_f0_hz
                    .filter(|f| *f >= self.config.min_freq_hz)
                    .unwrap_or(candidate_hz);
                current = candidate;
                replaced = true;
                break;
            }

            if !replaced {
                break;
            }
        }

        Ok(seed_hz)
    }

    fn find_best_local_peak(
        &self,
        k_start: usize,
        k_end: usize,
        peak_threshold: f64,
    ) -> Option<usize> {
        let mut best_idx: Option<usize> = None;
        let mut best_mag = f64::NEG_INFINITY;

        for k in k_start..=k_end {
            if k == 0 {
                continue;
            }
            let prev_idx = k.saturating_sub(1);
            let next_idx = k.saturating_add(1);

            let (Some(&prev_mag), Some(&curr_mag), Some(&next_mag)) = (
                self.magnitude_spectrum.get(prev_idx),
                self.magnitude_spectrum.get(k),
                self.magnitude_spectrum.get(next_idx),
            ) else {
                continue;
            };

            let is_local_max = curr_mag >= prev_mag && curr_mag >= next_mag;
            if is_local_max && curr_mag >= peak_threshold && curr_mag > best_mag {
                best_mag = curr_mag;
                best_idx = Some(k);
            }
        }

        best_idx
    }
}

/// One usable partial as a point on the regression line.
struct FitPoint {
    /// `h^2`
    x: f64,
    /// `(f_h / h)^2`
    y: f64,
    /// Squared amplitude: louder partials are measured better.
    weight: f64,
}

/// Turns a partial into a regression point, or `None` if it carries no usable
/// information (harmonic 0, or a non-positive frequency or amplitude).
fn fit_point(partial: &PartialPeak) -> Result<Option<FitPoint>, TruePitchError> {
    if !partial.frequency_hz.is_finite() || !partial.amplitude.is_finite() {
        return Err(TruePitchError::NonFiniteInput);
    }
    if partial.harmonic_number == 0 || partial.frequency_hz <= 0.0 || partial.amplitude <= 0.0 {
        return Ok(None);
    }

    let h = usize_to_f64(partial.harmonic_number)?;
    let f_over_h = partial.frequency_hz / h;
    let point = FitPoint {
        x: h * h,
        y: f_over_h * f_over_h,
        weight: partial.amplitude * partial.amplitude,
    };
    let usable = point.x.is_finite()
        && point.y.is_finite()
        && point.weight.is_finite()
        && point.weight > 0.0;
    Ok(usable.then_some(point))
}

/// Counts distinct harmonic numbers, up to the number the fit needs.
struct DistinctHarmonics {
    seen: [usize; INHARMONICITY_MIN_PARTIALS],
    len: usize,
}

impl DistinctHarmonics {
    fn new() -> Self {
        Self {
            seen: [0; INHARMONICITY_MIN_PARTIALS],
            len: 0,
        }
    }

    fn insert(&mut self, harmonic: usize) {
        if self.seen.iter().take(self.len).any(|&h| h == harmonic) {
            return;
        }
        if let Some(slot) = self.seen.get_mut(self.len) {
            *slot = harmonic;
            self.len = self.len.saturating_add(1);
        }
    }
}

/// Estimates refined `f0` and string inharmonicity `B` from extracted partials.
///
/// A stiff string has partials at `f_h = h * f0 * sqrt(1 + B * h^2)`, so
/// `(f_h / h)^2 = f0^2 + f0^2 * B * h^2` is a straight line in `h^2`. This fits
/// that line by weighted least squares and reads `f0 = sqrt(intercept)` and
/// `B = slope / intercept`.
///
/// Partials with harmonic number 0, or a non-positive frequency or amplitude,
/// are skipped. A slightly negative `B` (down to `-1e-4`) is measurement
/// jitter and is clamped to 0.
///
/// Performs zero heap allocations and runs in `O(n)` time.
///
/// # Errors
///
/// - `NonFiniteInput`: a partial has a non-finite frequency or amplitude.
/// - `InsufficientPartials`: fewer than 3 distinct usable harmonic numbers,
///   or all of them give the same `h^2`, so no line can be fitted.
/// - `UnphysicalInharmonicity`: the intercept is not positive (`b` is `NaN`),
///   or `B` falls outside `[-1e-4, 0.05]`.
pub fn estimate_inharmonicity(
    partials: &[PartialPeak],
) -> Result<InharmonicityEstimate, TruePitchError> {
    // Pass 1: weighted means of x and y.
    let mut weight_sum = 0.0_f64;
    let mut wx_sum = 0.0_f64;
    let mut wy_sum = 0.0_f64;
    let mut used = 0_usize;
    let mut distinct = DistinctHarmonics::new();

    for partial in partials {
        let Some(point) = fit_point(partial)? else {
            continue;
        };
        weight_sum += point.weight;
        wx_sum += point.weight * point.x;
        wy_sum += point.weight * point.y;
        used = used.saturating_add(1);
        distinct.insert(partial.harmonic_number);
    }

    if distinct.len < INHARMONICITY_MIN_PARTIALS {
        return Err(TruePitchError::InsufficientPartials {
            found: distinct.len,
            required: INHARMONICITY_MIN_PARTIALS,
        });
    }
    if !weight_sum.is_finite() || weight_sum <= 0.0 || !wx_sum.is_finite() || !wy_sum.is_finite() {
        return Err(TruePitchError::InsufficientPartials {
            found: 0,
            required: INHARMONICITY_MIN_PARTIALS,
        });
    }
    let x_mean = wx_sum / weight_sum;
    let y_mean = wy_sum / weight_sum;

    // Pass 2: spread of x and covariance of x and y about those means.
    let mut s_xx = 0.0_f64;
    let mut s_xy = 0.0_f64;
    for partial in partials {
        let Some(point) = fit_point(partial)? else {
            continue;
        };
        let dx = point.x - x_mean;
        let dy = point.y - y_mean;
        s_xx += point.weight * dx * dx;
        s_xy += point.weight * dx * dy;
    }
    if !s_xx.is_finite() || s_xx <= REGRESSION_DENOM_EPSILON || !s_xy.is_finite() {
        return Err(TruePitchError::InsufficientPartials {
            found: used,
            required: INHARMONICITY_MIN_PARTIALS,
        });
    }

    let slope = s_xy / s_xx;
    let intercept = y_mean - slope * x_mean;
    if !slope.is_finite() || !intercept.is_finite() || intercept <= 0.0 {
        return Err(TruePitchError::UnphysicalInharmonicity { b: f64::NAN });
    }

    let raw_b = slope / intercept;
    if !raw_b.is_finite() || !(INHARMONICITY_NEG_JITTER_TOL..=INHARMONICITY_MAX_B).contains(&raw_b)
    {
        return Err(TruePitchError::UnphysicalInharmonicity { b: raw_b });
    }

    let f0_hz = intercept.sqrt();
    if !f0_hz.is_finite() || f0_hz <= 0.0 {
        return Err(TruePitchError::UnphysicalInharmonicity { b: raw_b });
    }

    Ok(InharmonicityEstimate {
        f0_hz,
        inharmonicity_b: raw_b.max(0.0),
        partials_used: used,
    })
}

/// Combines an `InharmonicityEstimate` with `ScalaScale::evaluate` into a `TunerReading`.
pub fn evaluate_tuner(
    estimate: InharmonicityEstimate,
    scale: &ScalaScale,
    root_hz: f64,
) -> Result<TunerReading, TruePitchError> {
    if !estimate.f0_hz.is_finite() || !estimate.inharmonicity_b.is_finite() {
        return Err(TruePitchError::NonFiniteInput);
    }
    // `scale.evaluate` rejects a bad `root_hz` with `InvalidArgument`.
    let ScaleMatch {
        degree,
        target_hz,
        cents_offset,
    } = scale.evaluate(estimate.f0_hz, root_hz)?;

    Ok(TunerReading {
        f0_hz: estimate.f0_hz,
        inharmonicity_b: estimate.inharmonicity_b,
        partials_used: estimate.partials_used,
        degree,
        target_hz,
        cents_offset,
    })
}

fn parabolic_delta(spectrum: &[f64], peak_idx: usize) -> f64 {
    if peak_idx == 0 {
        return 0.0;
    }
    let prev_idx = peak_idx.saturating_sub(1);
    let next_idx = peak_idx.saturating_add(1);

    let (Some(&alpha), Some(&beta), Some(&gamma)) = (
        spectrum.get(prev_idx),
        spectrum.get(peak_idx),
        spectrum.get(next_idx),
    ) else {
        return 0.0;
    };

    if !alpha.is_finite() || !beta.is_finite() || !gamma.is_finite() || beta <= 0.0 {
        return 0.0;
    }

    let denom = alpha - 2.0 * beta + gamma;
    if !denom.is_finite() || denom >= -CONCAVITY_EPSILON * beta {
        return 0.0;
    }

    let delta = 0.5 * (alpha - gamma) / denom;
    if !delta.is_finite() {
        return 0.0;
    }

    delta.clamp(-0.5, 0.5)
}

fn usize_to_f64(value: usize) -> Result<f64, TruePitchError> {
    let as_u32 = u32::try_from(value)
        .map_err(|_| TruePitchError::InvalidConfig("usize exceeds u32 range"))?;
    Ok(f64::from(as_u32))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn rounded_nonneg_to_usize(value: f64) -> Result<usize, TruePitchError> {
    if !value.is_finite() || value < 0.0 {
        return Err(TruePitchError::InvalidConfig(
            "expected finite non-negative float for index conversion",
        ));
    }
    let rounded = value.round();
    if !rounded.is_finite() || rounded < 0.0 || rounded > f64::from(u32::MAX) {
        return Err(TruePitchError::InvalidConfig(
            "rounded float out of u32 range",
        ));
    }
    let as_u32_rounded = rounded as u32;
    usize::try_from(as_u32_rounded)
        .map_err(|_| TruePitchError::InvalidConfig("u32 does not fit in usize"))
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
        let cfg = AnalyzerConfig {
            sample_rate_hz: 48000.0,
            frame_size: 16384,
            min_freq_hz: 40.0,
            max_freq_hz: 1500.0,
            max_partials: 8,
            noise_floor_db: -65.0,
        };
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
        let cfg = AnalyzerConfig {
            sample_rate_hz: 48000.0,
            frame_size: 16384,
            min_freq_hz: 40.0,
            max_freq_hz: 1500.0,
            max_partials: 8,
            noise_floor_db: -65.0,
        };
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
        let cfg = AnalyzerConfig {
            sample_rate_hz: 48000.0,
            frame_size: 16384,
            min_freq_hz: 40.0,
            max_freq_hz: 1500.0,
            max_partials: 8,
            noise_floor_db: -65.0,
        };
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
        let cfg = AnalyzerConfig {
            sample_rate_hz: 48000.0,
            frame_size: 16384,
            min_freq_hz: 40.0,
            max_freq_hz: 1500.0,
            max_partials: 8,
            noise_floor_db: -65.0,
        };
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
