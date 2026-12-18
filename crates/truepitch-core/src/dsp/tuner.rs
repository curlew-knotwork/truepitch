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

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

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
