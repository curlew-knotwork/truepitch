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
//! Known gap (BACKLOG TP-11): nothing checks how well the line fits. Any three
//! peaks with distinct harmonic numbers give a line, so noise can pass.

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
