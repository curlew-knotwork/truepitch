//! Stage 1: find the note's fundamental, roughly.
//!
//! Two steps. `estimate_f0_seed_hps` makes a first guess with a harmonic product
//! spectrum: it scores each candidate pitch by how strong the spectrum is at the
//! candidate's multiples. That guess can be an alias of the real pitch, an
//! octave or a fifth too high, when the fundamental is much weaker than the
//! overtones, as it is on a low string heard through a small microphone.
//! `disambiguate_f0_seed` then asks whether a lower candidate explains the
//! spectrum at least as well, and switches to it if so.
//!
//! The result is a seed, good to a fraction of a bin. The stiffness fit (stage 3)
//! refines it. Everything here only reads the spectrum and allocates nothing.

use std::ops::RangeInclusive;

use super::numeric::{rounded_nonneg_to_usize, usize_to_f64};
use super::spectrum::Spectrum;
use super::MIN_VALID_PARTIALS;
use crate::{AnalyzerConfig, TruePitchError};

/// How many multiples of a candidate the rough-pitch score looks at, at most.
/// More than six reach into partials that are weak and, on a stiff string,
/// already stretched away from the multiple.
const HPS_MAX_HARMONICS: usize = 6;
/// Added to every magnitude before `ln`, so an empty bin scores a large
/// negative number instead of `-inf`.
const HPS_MAG_FLOOR: f64 = 1e-6;

// Alias guard (see `disambiguate_f0_seed`).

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

/// The seed for this frame: a rough pitch, corrected if it is an alias.
///
/// # Errors
///
/// `InsufficientPartials` if no candidate in the configured range scores, or
/// the best one falls outside it.
pub(super) fn find_f0_seed(
    spectrum: &Spectrum,
    config: &AnalyzerConfig,
) -> Result<f64, TruePitchError> {
    let rough_hz = estimate_f0_seed_hps(spectrum, config)?;
    disambiguate_f0_seed(spectrum, config, rough_hz)
}

/// Rough pitch by harmonic product spectrum.
///
/// Each candidate fundamental in `[min_freq_hz, max_freq_hz]` is scored by
/// how strong the spectrum is at its first few multiples, averaged in log
/// magnitude with lower multiples counting more. The winning bin is then
/// refined between bins. This is a first guess only: a weak fundamental can
/// make it an alias, which `disambiguate_f0_seed` corrects.
fn estimate_f0_seed_hps(
    spectrum: &Spectrum,
    config: &AnalyzerConfig,
) -> Result<f64, TruePitchError> {
    let candidate_bins = candidate_bin_range(spectrum, config)?;
    let last_bin = spectrum.last_search_bin();
    let harmonic_cap = config.max_partials.min(HPS_MAX_HARMONICS);

    let mut best_bin: Option<usize> = None;
    let mut best_score = f64::NEG_INFINITY;
    for k in candidate_bins {
        // A candidate needs room for at least two multiples below Nyquist.
        let harmonics = harmonic_cap.min(last_bin / k);
        if harmonics < 2 {
            continue;
        }
        let Some(score) = hps_score(spectrum, k, harmonics)? else {
            continue;
        };
        if score > best_score {
            best_score = score;
            best_bin = Some(k);
        }
    }

    let seed_bin = best_bin.ok_or_else(no_seed)?;
    if !best_score.is_finite() {
        return Err(no_seed());
    }

    let f0_seed_hz = spectrum.refined_hz(seed_bin)?;
    if !f0_seed_hz.is_finite() || f0_seed_hz < config.min_freq_hz || f0_seed_hz > config.max_freq_hz
    {
        return Err(no_seed());
    }
    Ok(f0_seed_hz)
}

/// The bins worth trying as a fundamental: those inside `[min_freq_hz,
/// max_freq_hz]`, never bin 0 (DC), and never one without a neighbour on each
/// side.
fn candidate_bin_range(
    spectrum: &Spectrum,
    config: &AnalyzerConfig,
) -> Result<RangeInclusive<usize>, TruePitchError> {
    let last_bin = spectrum.last_search_bin();
    if last_bin < 1 {
        return Err(no_seed());
    }

    let min_bin_raw = (config.min_freq_hz / spectrum.bin_hz()).ceil();
    let max_bin_raw = (config.max_freq_hz / spectrum.bin_hz()).floor();
    if !min_bin_raw.is_finite() || !max_bin_raw.is_finite() {
        return Err(no_seed());
    }

    let min_bin = rounded_nonneg_to_usize(min_bin_raw)?.max(1);
    let max_bin = rounded_nonneg_to_usize(max_bin_raw)?.min(last_bin);
    if min_bin > max_bin {
        return Err(no_seed());
    }
    Ok(min_bin..=max_bin)
}

/// Score of candidate bin `k`: the weighted mean of the log magnitudes at
/// `k, 2k, ..., harmonics * k`, with multiple `h` weighted `1/h` so the lower,
/// steadier partials count most. `None` if a multiple falls off the end of the
/// spectrum or has no finite log.
fn hps_score(
    spectrum: &Spectrum,
    k: usize,
    harmonics: usize,
) -> Result<Option<f64>, TruePitchError> {
    let mut weighted_log_sum = 0.0_f64;
    let mut weight_sum = 0.0_f64;
    for h in 1..=harmonics {
        let Some(bin) = k.checked_mul(h) else {
            return Ok(None);
        };
        let Some(magnitude) = spectrum.magnitude(bin) else {
            return Ok(None);
        };
        let weight = 1.0 / usize_to_f64(h)?;
        let term = (magnitude + HPS_MAG_FLOOR).ln();
        if !term.is_finite() {
            return Ok(None);
        }
        weighted_log_sum += weight * term;
        weight_sum += weight;
    }
    if weight_sum <= 0.0 {
        return Ok(None);
    }
    Ok(Some(weighted_log_sum / weight_sum))
}

/// The error for "no usable fundamental found": it is what every way of failing
/// to seed reports, so the caller sees one cause.
fn no_seed() -> TruePitchError {
    TruePitchError::InsufficientPartials {
        found: 0,
        required: MIN_VALID_PARTIALS,
    }
}

/// Looks for partial peaks at the multiples of `candidate_hz` and records
/// how well they fit. `reference_hz` is the seed the candidate would
/// replace; peaks are judged against its multiples.
fn gather_seed_evidence(
    spectrum: &Spectrum,
    config: &AnalyzerConfig,
    candidate_hz: f64,
    reference_hz: f64,
) -> Result<SeedEvidence, TruePitchError> {
    let mut evidence = SeedEvidence {
        peaks: 0,
        off_multiple_peaks: 0,
        total_amplitude: 0.0,
        off_multiple_amplitude: 0.0,
        refined_f0_hz: None,
    };
    let mut strongest_low_amplitude = 0.0_f64;

    for h in 1..=config.max_partials {
        let h_f64 = usize_to_f64(h)?;
        let predicted_hz = h_f64 * candidate_hz;
        if !spectrum.covers(predicted_hz) {
            break;
        }

        let Some(peak) = spectrum.find_peak_near(predicted_hz)? else {
            continue;
        };

        evidence.peaks = evidence.peaks.saturating_add(1);
        evidence.total_amplitude += peak.amplitude;

        if h <= ALIAS_REFINE_MAX_HARMONIC && peak.amplitude > strongest_low_amplitude {
            strongest_low_amplitude = peak.amplitude;
            evidence.refined_f0_hz = Some(peak.frequency_hz / h_f64);
        }

        let multiples_of_reference = peak.frequency_hz / reference_hz;
        let distance = (multiples_of_reference - multiples_of_reference.round()).abs();
        if distance > ALIAS_OFF_MULTIPLE_TOLERANCE {
            evidence.off_multiple_peaks = evidence.off_multiple_peaks.saturating_add(1);
            evidence.off_multiple_amplitude += peak.amplitude;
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
    spectrum: &Spectrum,
    config: &AnalyzerConfig,
    initial_seed_hz: f64,
) -> Result<f64, TruePitchError> {
    let mut seed_hz = initial_seed_hz;
    let mut current = gather_seed_evidence(spectrum, config, seed_hz, seed_hz)?;

    for _ in 0..ALIAS_MAX_STEPS {
        let mut replaced = false;

        for divisor in ALIAS_DIVISORS {
            let candidate_hz = seed_hz / divisor;
            if !candidate_hz.is_finite() || candidate_hz < config.min_freq_hz {
                continue;
            }

            let candidate = gather_seed_evidence(spectrum, config, candidate_hz, seed_hz)?;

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
                .filter(|f| *f >= config.min_freq_hz)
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
