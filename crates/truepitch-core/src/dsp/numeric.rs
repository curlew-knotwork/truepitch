//! Checked number conversions for index and frequency maths.
//!
//! `AGENTS.md` bans raw `as` casts, so every `usize` to `f64` and `f64` to `usize`
//! conversion in the analysis goes through these two. A value that does not fit
//! is an error, never a silent wrap or truncation.

use crate::TruePitchError;

/// Converts an index or count to `f64`. Fails above `u32::MAX`, far beyond any frame size.
pub(super) fn usize_to_f64(value: usize) -> Result<f64, TruePitchError> {
    let as_u32 = u32::try_from(value)
        .map_err(|_| TruePitchError::InvalidConfig("usize exceeds u32 range"))?;
    Ok(f64::from(as_u32))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
/// Rounds a finite, non-negative float to the nearest `usize`, for turning a
/// frequency into a bin index. Fails for a negative, non-finite or `u32`-overflowing value.
pub(super) fn rounded_nonneg_to_usize(value: f64) -> Result<usize, TruePitchError> {
    if !value.is_finite() || value < 0.0 {
        return Err(TruePitchError::InvalidConfig(
            "expected finite non-negative float for index conversion",
        ));
    }
    let rounded = value.round();
    if !rounded.is_finite() || rounded < 0.0 || rounded > f64::from(u32::MAX) {
        return Err(TruePitchError::InvalidConfig(
            "rounded float out of u32 range",
        ));
    }
    // `rounded` is finite, not negative and at most `u32::MAX`, so this cannot truncate.
    let as_u32_rounded = rounded as u32;
    usize::try_from(as_u32_rounded)
        .map_err(|_| TruePitchError::InvalidConfig("u32 does not fit in usize"))
}
