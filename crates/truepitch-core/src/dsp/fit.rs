//! Stage 3: fit the stiffness curve through the partials.
//!
//! A stiff string has partials at `f_h = h * f0 * sqrt(1 + B * h^2)`. Squaring
//! `f_h / h` turns that into a straight line in `h^2`:
//! `(f_h / h)^2 = f0^2 + f0^2 * B * h^2`. So the whole job is a weighted
//! straight-line fit. Its intercept gives `f0` and its slope over the intercept
//! gives `B`.
//!
//! This stage knows nothing about spectra or FFTs. It takes partials and returns
//! an estimate, which is why it can be tested with exact, hand-made inputs. It
//! does not allocate: the fit makes two passes over the slice instead of
//! collecting points.
//!
//! A line can be drawn through any three peaks, so noise would pass if the fit
//! stopped there. It does not: the fit also measures how far the partials miss
//! the line and refuses the frame as a `PoorFit` above `MAX_FIT_RESIDUAL`.

use super::numeric::usize_to_f64;
use super::types::{InharmonicityEstimate, PartialPeak};
use crate::TruePitchError;

/// The fit needs this many distinct harmonic numbers: two points always make a
/// line, so a third is the first that says anything about whether it is one.
pub(super) const INHARMONICITY_MIN_PARTIALS: usize = 3;
/// A fitted `B` slightly below zero is measurement jitter, not a real negative
/// stiffness. It is clamped to 0 down to this value and rejected below it.
const INHARMONICITY_NEG_JITTER_TOL: f64 = -1e-4;
/// Above this `B` the string is not a string any more (the short bass strings of
/// a piano sit near 1e-2). Rejected as unphysical.
const INHARMONICITY_MAX_B: f64 = 0.05;
/// The most a set of partials may miss its fitted line and still be one note.
///
/// The miss is the weighted RMS distance of the points from the line, divided
/// by the line's weighted mean height: `sqrt(SSR / sum(w)) / mean(y)`. It is
/// dimensionless. A true stiff string scores near zero (median about 0.0005
/// at the app's frame size); noise scores about a hundred times worse.
///
/// 0.008 comes from the TP-11 measurement in `SPEC.md` section 4.2: about
/// 6,400 synthetic frames (clean strings from 31 to 660 Hz, strings in white,
/// pink and brown noise, decaying plucks, 3,300 frames of noise alone), then a
/// 13,000-frame grid at both sample rates. At 0.008 and the app's settings:
///
/// - 99.8% of correct readings are kept;
/// - 3 of the 58 wrong string readings survive (5%);
/// - 0.64% of noise-only frames still read, down from 54%.
///
/// It is not 0.004, which was tried first. A clean 41 Hz note at 44.1 kHz
/// scored up to 0.0042 and a clean 110 Hz note in a 4096-sample frame scored
/// 0.0059, so 0.004 refused real notes. 0.008 leaves about twice that margin.
///
/// The trade is smooth: 0.004 keeps 99.1% of correct readings and 0.01 lets
/// 10% of the wrong ones through. If real recordings show good notes being
/// dropped, raise it; if noise gets through, lower it. Re-measure first, as
/// described in `SPEC.md` section 4.2.
pub(super) const MAX_FIT_RESIDUAL: f64 = 0.008;
/// When the usable partials all share one `h^2`, the line is undefined. The
/// spread of `x` falls under this and the fit gives up.
const REGRESSION_DENOM_EPSILON: f64 = 1e-12;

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
/// - `PoorFit`: the partials miss the fitted line by more than
///   `MAX_FIT_RESIDUAL`, so they are probably not one stiff string.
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

    // Pass 2: spread of x, covariance of x and y, and spread of y, about those means.
    let mut s_xx = 0.0_f64;
    let mut s_xy = 0.0_f64;
    let mut s_yy = 0.0_f64;
    for partial in partials {
        let Some(point) = fit_point(partial)? else {
            continue;
        };
        let dx = point.x - x_mean;
        let dy = point.y - y_mean;
        s_xx += point.weight * dx * dx;
        s_xy += point.weight * dx * dy;
        s_yy += point.weight * dy * dy;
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

    // What the line fails to explain: the spread of y, less the part the slope
    // accounts for. (It is the sum of squared residuals, kept from going
    // slightly negative by rounding.)
    let unexplained = (s_yy - s_xy * s_xy / s_xx).max(0.0);
    let residual = (unexplained / weight_sum).sqrt() / y_mean;
    if !residual.is_finite() || residual > MAX_FIT_RESIDUAL {
        return Err(TruePitchError::PoorFit { residual });
    }

    Ok(InharmonicityEstimate {
        f0_hz,
        inharmonicity_b: raw_b.max(0.0),
        partials_used: used,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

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

    /// Partials at fixed `h * f0` positions, each moved by `shift_cents[i]`.
    fn shifted_partials(
        f0_hz: f64,
        b: f64,
        harmonics: &[usize],
        shift_cents: &[f64],
    ) -> Result<Vec<PartialPeak>, Box<dyn std::error::Error>> {
        let mut peaks = Vec::new();
        for (&h, &cents) in harmonics.iter().zip(shift_cents) {
            let h_f64 = f64::from(u32::try_from(h)?);
            let exact_hz = f0_hz * h_f64 * (1.0 + b * h_f64 * h_f64).sqrt();
            peaks.push(PartialPeak {
                harmonic_number: h,
                frequency_hz: exact_hz * (cents / 1200.0).exp2(),
                amplitude: 1.0 / h_f64,
            });
        }
        Ok(peaks)
    }

    #[test]
    fn one_partial_far_off_the_curve_is_a_poor_fit() -> TestResult {
        // Eight partials of a 110 Hz string, but the fourth sits 50 cents high:
        // a real spectral peak, and not on this string's curve. (Think of a
        // neighbouring string's partial landing inside the search window.)
        let harmonics = [1, 2, 3, 4, 5, 6, 7, 8];
        let shifts = [0.0, 0.0, 0.0, 50.0, 0.0, 0.0, 0.0, 0.0];
        let partials = shifted_partials(110.0, 3e-4, &harmonics, &shifts)?;

        let result = estimate_inharmonicity(&partials);

        let Err(TruePitchError::PoorFit { residual }) = result else {
            return Err(format!("expected PoorFit, got {result:?}").into());
        };
        // Measured 0.0115, so this is over the 0.008 limit by a clear margin.
        assert!(residual > MAX_FIT_RESIDUAL, "residual {residual}");
        Ok(())
    }

    #[test]
    fn a_pattern_that_drives_b_negative_is_unphysical_before_it_is_a_poor_fit() -> TestResult {
        // Alternating 60 cents up and down tilts the fitted line so far that B
        // comes out about -0.0015, below the -1e-4 jitter tolerance. That check
        // runs first, so the frame is refused as unphysical. Pinned because the
        // order of the two checks decides which error a caller sees.
        let harmonics = [1, 2, 3, 4, 5, 6, 7, 8];
        let shifts = [60.0, -60.0, 60.0, -60.0, 60.0, -60.0, 60.0, -60.0];
        let partials = shifted_partials(110.0, 3e-4, &harmonics, &shifts)?;

        assert!(matches!(
            estimate_inharmonicity(&partials),
            Err(TruePitchError::UnphysicalInharmonicity { .. })
        ));
        Ok(())
    }

    #[test]
    fn a_real_string_with_small_measurement_error_is_not_a_poor_fit() -> TestResult {
        // Every partial is off by up to 3 cents, about what a 16384-point
        // spectrum gives on a clean note. This must still be accepted.
        let harmonics = [1, 2, 3, 4, 5, 6, 7, 8];
        let shifts = [2.0, -3.0, 1.5, -2.0, 3.0, -1.0, 2.5, -2.5];
        let partials = shifted_partials(110.0, 3e-4, &harmonics, &shifts)?;

        let estimate = estimate_inharmonicity(&partials)?;

        assert!((estimate.f0_hz - 110.0).abs() < 0.5, "{estimate:?}");
        Ok(())
    }

    #[test]
    fn exact_stiff_string_partials_have_no_residual() -> TestResult {
        let harmonics = [1, 2, 3, 4, 5, 6, 7, 8];
        let partials = shifted_partials(82.41, 1e-3, &harmonics, &[0.0; 8])?;
        assert!(estimate_inharmonicity(&partials).is_ok());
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
}
