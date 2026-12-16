use std::error::Error;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TruePitchError {
    InvalidConfig(&'static str),
    NonFiniteInput,
    FrameLengthMismatch { expected: usize, actual: usize },
    SignalBelowNoiseFloor { rms_db: f64, floor_db: f64 },
    InsufficientPartials { found: usize, required: usize },
    UnphysicalInharmonicity { b: f64 },
    ScalaParseError(&'static str),
}

impl fmt::Display for TruePitchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid configuration: {msg}"),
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
            Self::UnphysicalInharmonicity { b } => {
                write!(f, "unphysical inharmonicity coefficient B: {b}")
            }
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
    fn all_error_variants_implement_display_and_error() -> Result<(), fmt::Error> {
        let variants = [
            TruePitchError::InvalidConfig("bad config"),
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
