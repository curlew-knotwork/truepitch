//! Stage 4: place the estimate on a scale.
//!
//! The only stage that knows about `ScalaScale`. The scale maths itself lives
//! in `scala.rs`; this just joins an `InharmonicityEstimate` to a
//! `ScaleMatch` and returns one `TunerReading`.

use super::types::{InharmonicityEstimate, TunerReading};
use crate::{ScalaScale, ScaleMatch, TruePitchError};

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
