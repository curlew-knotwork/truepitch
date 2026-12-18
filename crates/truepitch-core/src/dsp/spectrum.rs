//! A read-only view of one frame's magnitude spectrum, and the peak finding on it.
//!
//! The rough-pitch search and the partial search ask the spectrum the same
//! questions: where is the strongest peak near this frequency, and where
//! exactly does it sit? Answering them here keeps both stages away from the
//! analyzer's buffers, and lets this file be tested with hand-made spectra.
//!
//! Magnitudes are linear and window-compensated, from bin 0 (DC) up to the
//! Nyquist bin, and bin `k` sits at `k * bin_hz`. A "peak" is a local maximum
//! that stands clearly above the frame's average level. Its frequency is
//! refined between bins by parabolic interpolation.

use super::numeric::{rounded_nonneg_to_usize, usize_to_f64};
use crate::TruePitchError;

/// A local maximum counts as a peak only above this many times the mean
/// magnitude of the frame. A heuristic: low enough to keep weak partials,
/// high enough to stay clear of the noise floor.
const PEAK_NOISE_MULTIPLIER: f64 = 2.0;
/// Half-width of the search window around a predicted partial, as a fraction
/// of its frequency. Wide enough for a stiff string's stretch: at `B = 1e-3`
/// partial 8 sits about 3% above `8 * f0`.
const PARTIAL_WINDOW_FRACTION: f64 = 0.03;
/// The window is never narrower than this many bins each side. For a low note
/// 3% is under one bin (30 Hz gives 0.9 Hz, and a bin is 2.9 Hz at 48 kHz).
const PARTIAL_MIN_HALF_BINS: usize = 2;
/// Below this relative curvature three bins are too flat to hold a parabola,
/// and the peak is left at its bin centre.
const CONCAVITY_EPSILON: f64 = 1e-15;

/// One located spectral peak.
#[derive(Debug, Clone, Copy)]
pub(super) struct Peak {
    /// Frequency after parabolic interpolation, in Hz.
    pub(super) frequency_hz: f64,
    /// Linear magnitude at the peak's bin.
    pub(super) amplitude: f64,
}

/// The magnitude spectrum of one frame, borrowed from the analyzer.
pub(super) struct Spectrum<'a> {
    magnitudes: &'a [f64],
    bin_hz: f64,
    nyquist_hz: f64,
    peak_threshold: f64,
}

impl<'a> Spectrum<'a> {
    /// Wraps `magnitudes` (bin 0 to Nyquist) and works out the peak threshold.
    ///
    /// # Errors
    ///
    /// `InvalidConfig` if the bin count does not fit in a `u32`, which no valid
    /// frame size reaches.
    pub(super) fn new(
        magnitudes: &'a [f64],
        bin_hz: f64,
        nyquist_hz: f64,
    ) -> Result<Self, TruePitchError> {
        Ok(Self {
            magnitudes,
            bin_hz,
            nyquist_hz,
            peak_threshold: peak_threshold(magnitudes)?,
        })
    }

    pub(super) fn bin_hz(&self) -> f64 {
        self.bin_hz
    }

    /// Magnitude of `bin`, or `None` past the end.
    pub(super) fn magnitude(&self, bin: usize) -> Option<f64> {
        self.magnitudes.get(bin).copied()
    }

    /// The last bin worth searching: one below Nyquist, so that every bin from
    /// 1 to here has a neighbour on each side.
    pub(super) fn last_search_bin(&self) -> usize {
        self.magnitudes.len().saturating_sub(2)
    }

    /// Whether `hz` can be measured: finite, and at least one bin below Nyquist.
    pub(super) fn covers(&self, hz: f64) -> bool {
        hz.is_finite() && hz < self.nyquist_hz - self.bin_hz
    }

    /// Frequency of the peak at `bin`, refined between bins by parabolic
    /// interpolation of the three magnitudes around it.
    pub(super) fn refined_hz(&self, bin: usize) -> Result<f64, TruePitchError> {
        let delta = parabolic_delta(self.magnitudes, bin);
        Ok((usize_to_f64(bin)? + delta) * self.bin_hz)
    }

    /// The strongest peak in a window around `predicted_hz`, if there is one.
    ///
    /// The window reaches `PARTIAL_WINDOW_FRACTION` of the frequency each way,
    /// and at least `PARTIAL_MIN_HALF_BINS` bins. `None` means nothing in it is
    /// a local maximum above the peak threshold.
    pub(super) fn find_peak_near(&self, predicted_hz: f64) -> Result<Option<Peak>, TruePitchError> {
        let last_bin = self.last_search_bin();
        let half_width_hz = PARTIAL_WINDOW_FRACTION * predicted_hz;
        let half_bins =
            rounded_nonneg_to_usize(half_width_hz / self.bin_hz)?.max(PARTIAL_MIN_HALF_BINS);
        let center_bin = rounded_nonneg_to_usize(predicted_hz / self.bin_hz)?.clamp(1, last_bin);

        let first = center_bin.saturating_sub(half_bins).max(1);
        let last = center_bin.saturating_add(half_bins).min(last_bin);
        if first > last {
            return Ok(None);
        }
        let Some(peak_bin) = self.strongest_local_maximum(first, last) else {
            return Ok(None);
        };

        let frequency_hz = self.refined_hz(peak_bin)?;
        let amplitude = self.magnitude(peak_bin).unwrap_or(0.0);
        if frequency_hz.is_finite() && frequency_hz > 0.0 && amplitude.is_finite() {
            Ok(Some(Peak {
                frequency_hz,
                amplitude,
            }))
        } else {
            Ok(None)
        }
    }

    /// The bin in `first..=last` with the largest magnitude among those that
    /// are local maxima above the peak threshold.
    fn strongest_local_maximum(&self, first: usize, last: usize) -> Option<usize> {
        let mut best_bin: Option<usize> = None;
        let mut best_magnitude = f64::NEG_INFINITY;

        for bin in first..=last {
            let (Some(before), Some(here), Some(after)) = (
                self.magnitude(bin.saturating_sub(1)),
                self.magnitude(bin),
                self.magnitude(bin.saturating_add(1)),
            ) else {
                continue;
            };

            let is_local_max = here >= before && here >= after;
            if is_local_max && here >= self.peak_threshold && here > best_magnitude {
                best_magnitude = here;
                best_bin = Some(bin);
            }
        }

        best_bin
    }
}

/// Twice the mean magnitude of the interior bins (all but DC and Nyquist).
/// Never zero, so a silent spectrum has no peaks instead of dividing by zero.
fn peak_threshold(magnitudes: &[f64]) -> Result<f64, TruePitchError> {
    let nyquist_bin = magnitudes.len().saturating_sub(1);
    let interior_count = nyquist_bin.saturating_sub(1);
    let interior_sum: f64 = magnitudes
        .get(1..nyquist_bin)
        .map_or(0.0, |interior| interior.iter().copied().sum());
    let mean = if interior_count > 0 {
        interior_sum / usize_to_f64(interior_count)?
    } else {
        0.0
    };
    Ok((PEAK_NOISE_MULTIPLIER * mean).max(f64::MIN_POSITIVE))
}

/// Offset, in bins and within `[-0.5, 0.5]`, from `peak_idx` to the top of the
/// parabola through that bin and its two neighbours. Zero when there is no
/// well-formed peak to interpolate.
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
