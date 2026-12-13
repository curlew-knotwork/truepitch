#![forbid(unsafe_code)]

use std::error::Error;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum TruePitchError {
    InvalidConfig(&'static str),
}

impl fmt::Display for TruePitchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "invalid configuration: {msg}"),
        }
    }
}

impl Error for TruePitchError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_is_error<E: Error + fmt::Display + fmt::Debug>(_err: &E) {}

    #[test]
    fn error_implements_display_and_error() -> Result<(), fmt::Error> {
        let err = TruePitchError::InvalidConfig("sample rate out of range");
        assert_is_error(&err);

        let mut formatted = String::new();
        fmt::write(&mut formatted, format_args!("{err}"))?;
        assert!(formatted.contains("sample rate out of range"));
        Ok(())
    }
}
