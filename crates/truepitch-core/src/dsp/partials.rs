//! Stage 2: collect the partials near the multiples of the seed.
//!
//! For each harmonic `h` up to `max_partials`, look for the strongest peak close
//! to `h * seed` and record its refined frequency and amplitude. A stiff string
//! puts its overtones a little above the exact multiples, which is why the
//! search window is wide (see `spectrum.rs`) and why the frequencies are kept
//! as measured. The stiffness fit (stage 3) is what interprets them.
//!
//! Harmonics with no peak are skipped, so the slice can have gaps in its
//! harmonic numbers. The slice is written in harmonic order.

use super::numeric::usize_to_f64;
use super::spectrum::Spectrum;
use super::types::PartialPeak;
use super::MIN_VALID_PARTIALS;
use crate::TruePitchError;

/// Fills `partials_out` with the peaks found near the multiples of `seed_hz`
/// and returns how many it wrote.
///
/// # Errors
///
/// `InsufficientPartials` if fewer than `MIN_VALID_PARTIALS` were found.
pub(super) fn collect_partials(
    spectrum: &Spectrum,
    seed_hz: f64,
    max_partials: usize,
    partials_out: &mut [PartialPeak],
) -> Result<usize, TruePitchError> {
    let mut partial_count = 0_usize;
    for h in 1..=max_partials {
        if partial_count >= partials_out.len() {
            break;
        }
        let h_f64 = usize_to_f64(h)?;
        let predicted_hz = h_f64 * seed_hz;
        if !spectrum.covers(predicted_hz) {
            break;
        }

        if let Some(peak) = spectrum.find_peak_near(predicted_hz)? {
            if let Some(out_slot) = partials_out.get_mut(partial_count) {
                *out_slot = PartialPeak {
                    harmonic_number: h,
                    frequency_hz: peak.frequency_hz,
                    amplitude: peak.amplitude,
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
    Ok(partial_count)
}
