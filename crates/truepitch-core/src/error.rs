//! The one error type returned by every fallible function in this crate.

use std::error::Error;
use std::fmt;

/// Why an analysis, a configuration or a scale was rejected.
///
/// Variants are split by what the caller can do about them: fix the
/// configuration, fix an argument, skip a frame that carries no pitch, or fix
/// a scale file. `#[non_exhaustive]`, so match with a wildcard arm.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TruePitchError {
    /// An `AnalyzerConfig` field is out of range. The message names the field
    /// and the allowed range.
    InvalidConfig(&'static str),
    /// A function argument is out of range, for example a non-positive
    /// frequency. The message names the argument.
    InvalidArgument(&'static str),
    /// A sample, partial or estimate contained `NaN` or an infinity.
    NonFiniteInput,
    /// A slice had the wrong length. For the sample slice `expected` is
    /// `frame_size`; for the partials slice it is `max_partials`.
    FrameLengthMismatch { expected: usize, actual: usize },
    /// The frame is quieter than `noise_floor_db`. This is normal during
    /// silence between notes; skip the frame. `rms_db` is `-inf` for an
    /// all-zero frame.
    SignalBelowNoiseFloor { rms_db: f64, floor_db: f64 },
    /// Too few harmonics were found to estimate pitch, or they did not span
    /// enough distinct harmonic numbers.
    InsufficientPartials { found: usize, required: usize },
    /// The fitted stiffness `b` is outside the physical range, or the fit has
    /// no positive `f0^2` intercept (then `b` is `NaN`).
    UnphysicalInharmonicity { b: f64 },
    /// The partials found are real spectral peaks, but they do not lie on the
    /// curve of one stiff string, so they are probably not one note (noise,
    /// hum, two strings at once). `residual` is how far they miss the curve, as
    /// a fraction of its height. Like `InsufficientPartials` it is normal in a
    /// noisy room: skip the frame.
    PoorFit { residual: f64 },
    /// The text is not a valid Scala `.scl` file. The message says why.
    ScalaParseError(&'static str),
}

impl fmt::Display for TruePitchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid configuration: {msg}"),
            Self::InvalidArgument(msg) => write!(f, "invalid argument: {msg}"),
            Self::NonFiniteInput => write!(f, "input contains non-finite sample values"),
            Self::FrameLengthMismatch { expected, actual } => {
                write!(
                    f,
                    "frame length mismatch: expected {expected} samples, got {actual}"
                )
            }
            Self::SignalBelowNoiseFloor { rms_db, floor_db } => {
                write!(
                    f,
                    "signal level {rms_db:.2} dBFS is below noise floor {floor_db:.2} dBFS"
                )
            }
            Self::InsufficientPartials { found, required } => {
                write!(
                    f,
                    "insufficient partials detected: found {found}, required at least {required}"
                )
            }
            Self::UnphysicalInharmonicity { b } if b.is_nan() => write!(
                f,
                "unphysical partials: the fit has no positive f0^2 intercept"
            ),
            Self::UnphysicalInharmonicity { b } => {
                write!(f, "unphysical inharmonicity coefficient B: {b}")
            }
            Self::PoorFit { residual } => write!(
                f,
                "partials do not fit one string: residual {residual:.4} of the fitted curve"
            ),
            Self::ScalaParseError(msg) => write!(f, "invalid Scala (.scl) data: {msg}"),
        }
    }
}

impl Error for TruePitchError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_is_error<E: Error + fmt::Display + fmt::Debug>(_err: &E) {}

    #[test]
    fn nan_inharmonicity_explains_itself_instead_of_printing_nan() {
        let message = TruePitchError::UnphysicalInharmonicity { b: f64::NAN }.to_string();
        assert!(message.contains("intercept"), "{message}");
        assert!(!message.contains("NaN"), "{message}");

        let message = TruePitchError::UnphysicalInharmonicity { b: 0.2 }.to_string();
        assert!(message.contains("0.2"), "{message}");
    }

    #[test]
    fn a_poor_fit_says_how_poor() {
        let message = TruePitchError::PoorFit { residual: 0.0421 }.to_string();
        assert!(message.contains("0.0421"), "{message}");
        assert!(message.contains("one string"), "{message}");
    }

    #[test]
    fn all_error_variants_implement_display_and_error() -> Result<(), fmt::Error> {
        let variants = [
            TruePitchError::InvalidConfig("bad config"),
            TruePitchError::InvalidArgument("bad argument"),
            TruePitchError::NonFiniteInput,
            TruePitchError::FrameLengthMismatch {
                expected: 4_096,
                actual: 2_048,
            },
            TruePitchError::SignalBelowNoiseFloor {
                rms_db: -72.5,
                floor_db: -60.0,
            },
            TruePitchError::InsufficientPartials {
                found: 1,
                required: 3,
            },
            TruePitchError::UnphysicalInharmonicity { b: -0.001 },
            TruePitchError::PoorFit { residual: 0.05 },
            TruePitchError::ScalaParseError("unexpected EOF"),
        ];

        for err in &variants {
            assert_is_error(err);
            let mut formatted = String::new();
            fmt::write(&mut formatted, format_args!("{err}"))?;
            if formatted.is_empty() {
                return Err(fmt::Error);
            }
        }
        Ok(())
    }
}
