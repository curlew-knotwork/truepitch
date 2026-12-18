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

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    /// 129 bins (a 256-point frame), 10 Hz apart, so Nyquist is 1280 Hz. Every
    /// bin is a faint 0.01; `bumps` sets chosen bins to chosen magnitudes.
    const BIN_COUNT: usize = 129;
    const BIN_HZ: f64 = 10.0;
    const NYQUIST_HZ: f64 = 1280.0;

    fn spectrum_with(bumps: &[(usize, f64)]) -> Vec<f64> {
        let mut magnitudes = vec![0.01_f64; BIN_COUNT];
        for &(bin, magnitude) in bumps {
            if let Some(slot) = magnitudes.get_mut(bin) {
                *slot = magnitude;
            }
        }
        magnitudes
    }

    #[test]
    fn a_peak_is_found_and_placed_between_bins() -> TestResult {
        // Bin 20 is 200 Hz. The right-hand neighbour is louder than the left,
        // so the true top of the peak lies a little above 200 Hz.
        let magnitudes = spectrum_with(&[(19, 0.5), (20, 1.0), (21, 0.8)]);
        let spectrum = Spectrum::new(&magnitudes, BIN_HZ, NYQUIST_HZ)?;

        let peak = spectrum.find_peak_near(205.0)?.ok_or("expected a peak")?;

        // Parabola through (0.5, 1.0, 0.8): offset 0.5 * (0.5 - 0.8) / (0.5 - 2 + 0.8).
        let expected_hz = (20.0 + 0.5 * (0.5 - 0.8) / (0.5 - 2.0 + 0.8)) * BIN_HZ;
        assert!((peak.frequency_hz - expected_hz).abs() < 1e-9, "{peak:?}");
        assert!((peak.amplitude - 1.0).abs() < 1e-12, "{peak:?}");
        Ok(())
    }

    #[test]
    fn a_flat_or_silent_spectrum_has_no_peaks() -> TestResult {
        for magnitudes in [vec![0.01_f64; BIN_COUNT], vec![0.0_f64; BIN_COUNT]] {
            let spectrum = Spectrum::new(&magnitudes, BIN_HZ, NYQUIST_HZ)?;
            assert!(spectrum.find_peak_near(200.0)?.is_none());
        }
        Ok(())
    }

    #[test]
    fn a_peak_outside_the_search_window_is_not_found() -> TestResult {
        // The window at 300 Hz reaches 2 bins (the minimum) each way, so it
        // covers 280 to 320 Hz and cannot see the peak at 200 Hz.
        let magnitudes = spectrum_with(&[(20, 1.0)]);
        let spectrum = Spectrum::new(&magnitudes, BIN_HZ, NYQUIST_HZ)?;
        assert!(spectrum.find_peak_near(300.0)?.is_none());
        assert!(spectrum.find_peak_near(200.0)?.is_some());
        Ok(())
    }

    #[test]
    fn a_low_note_still_gets_a_window_of_two_bins_each_way() -> TestResult {
        // At 30 Hz, 3% is 0.9 Hz: under a tenth of a bin. Without the two-bin
        // minimum the window would hold a single bin, and a peak one bin off the
        // prediction (a low string a few cents flat, or stiff) would be missed.
        let magnitudes = spectrum_with(&[(4, 1.0)]);
        let spectrum = Spectrum::new(&magnitudes, BIN_HZ, NYQUIST_HZ)?;

        let peak = spectrum.find_peak_near(30.0)?.ok_or("expected a peak")?;

        assert!((peak.frequency_hz - 40.0).abs() < 1e-9, "{peak:?}");
        // Two bins off is still inside; three is outside.
        assert!(spectrum.find_peak_near(20.0)?.is_some());
        assert!(spectrum.find_peak_near(10.0)?.is_none());
        Ok(())
    }

    #[test]
    fn the_stronger_of_two_peaks_in_the_window_wins() -> TestResult {
        let magnitudes = spectrum_with(&[(20, 1.0), (22, 0.6)]);
        let spectrum = Spectrum::new(&magnitudes, BIN_HZ, NYQUIST_HZ)?;

        let peak = spectrum.find_peak_near(210.0)?.ok_or("expected a peak")?;

        assert!((peak.amplitude - 1.0).abs() < 1e-12, "{peak:?}");
        assert!((peak.frequency_hz - 200.0).abs() < 1e-9, "{peak:?}");
        Ok(())
    }

    #[test]
    fn the_search_stops_one_bin_short_of_nyquist() -> TestResult {
        let magnitudes = spectrum_with(&[]);
        let spectrum = Spectrum::new(&magnitudes, BIN_HZ, NYQUIST_HZ)?;

        // 129 bins are numbered 0 to 128. Bin 127 is the last with a neighbour
        // above it, and the last one the search may centre on.
        assert_eq!(spectrum.last_search_bin(), 127);
        // `covers` demands a full bin of room below Nyquist (1280 - 10 Hz).
        assert!(spectrum.covers(1269.9));
        assert!(!spectrum.covers(1270.0));
        assert!(!spectrum.covers(f64::NAN));
        assert!(!spectrum.covers(f64::INFINITY));
        Ok(())
    }
}
