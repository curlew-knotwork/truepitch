//! Scala `.scl` scales: parsing, and matching a frequency to the nearest degree.
//!
//! A scale is stored as ratios above the root, ascending, and the last one is
//! the period (usually 2/1, the octave). Matching works in cents and folds the
//! pitch into one period first, so the same degrees repeat in every octave.
//!
//! Parsing allocates once and is meant for loading a file. `evaluate` does not
//! allocate and is safe to call for every audio frame.

use crate::TruePitchError;

const CENTS_PER_OCTAVE: f64 = 1_200.0;

/// The scale degree nearest to a measured frequency.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleMatch {
    /// Index of the matched degree. `0` is the root (and its repeats at each
    /// period); `1..=num_notes - 1` are the steps in between.
    pub degree: usize,
    /// The frequency that degree has in the octave of the measured pitch.
    pub target_hz: f64,
    /// How far the measured pitch is from `target_hz`, in cents. Positive is
    /// sharp.
    pub cents_offset: f64,
}

/// A parsed Scala scale. Build one with [`ScalaScale::parse`].
#[derive(Debug, Clone, PartialEq)]
pub struct ScalaScale {
    description: String,
    ratios: Vec<f64>,
}

fn strip_comment(line: &str) -> &str {
    match line.split_once('!') {
        Some((before, _)) => before,
        None => line,
    }
}

fn first_token(line: &str) -> Option<&str> {
    strip_comment(line).split_whitespace().next()
}

/// The largest integer an `f64` holds exactly.
const MAX_EXACT_INTEGER: u64 = 1 << 53;

/// Converts a whole number to `f64` without rounding.
///
/// A ratio like `p/q` is only as accurate as `p` and `q` are, so numbers
/// beyond `2^53` are rejected rather than silently rounded.
fn exact_f64(value: u64) -> Result<f64, TruePitchError> {
    const TOO_LARGE: TruePitchError =
        TruePitchError::ScalaParseError("integer is too large to represent exactly");
    if value > MAX_EXACT_INTEGER {
        return Err(TOO_LARGE);
    }
    // Two exact halves: no `as` cast needed.
    let high = u32::try_from(value >> 32).map_err(|_| TOO_LARGE)?;
    let low = u32::try_from(value & 0xFFFF_FFFF).map_err(|_| TOO_LARGE)?;
    Ok(f64::from(high) * 4_294_967_296.0 + f64::from(low))
}

fn parse_pitch_token(token: &str) -> Result<f64, TruePitchError> {
    if token.is_empty() {
        return Err(TruePitchError::ScalaParseError("empty pitch token"));
    }

    if token.contains('.') {
        let cents: f64 = token
            .parse()
            .map_err(|_| TruePitchError::ScalaParseError("invalid cents value"))?;
        if !cents.is_finite() || cents <= 0.0 {
            return Err(TruePitchError::ScalaParseError(
                "cents pitch step must be finite and positive",
            ));
        }
        let ratio = (cents / CENTS_PER_OCTAVE).exp2();
        if !ratio.is_finite() || ratio <= 1.0 {
            return Err(TruePitchError::ScalaParseError(
                "cents pitch step produced non-positive or non-octave ratio",
            ));
        }
        Ok(ratio)
    } else if token.contains('/') {
        let mut parts = token.split('/');
        let num_str = parts
            .next()
            .ok_or(TruePitchError::ScalaParseError("missing ratio numerator"))?;
        let den_str = parts
            .next()
            .ok_or(TruePitchError::ScalaParseError("missing ratio denominator"))?;
        if parts.next().is_some() {
            return Err(TruePitchError::ScalaParseError(
                "too many '/' delimiters in ratio",
            ));
        }

        let num: u64 = num_str
            .parse()
            .map_err(|_| TruePitchError::ScalaParseError("invalid ratio numerator"))?;
        let den: u64 = den_str
            .parse()
            .map_err(|_| TruePitchError::ScalaParseError("invalid ratio denominator"))?;

        if num == 0 || den == 0 || num <= den {
            return Err(TruePitchError::ScalaParseError(
                "ratio must have positive numerator/denominator with numerator > denominator",
            ));
        }

        let ratio = exact_f64(num)? / exact_f64(den)?;
        if !ratio.is_finite() || ratio <= 1.0 {
            return Err(TruePitchError::ScalaParseError("ratio evaluation invalid"));
        }
        Ok(ratio)
    } else {
        let steps: u64 = token
            .parse()
            .map_err(|_| TruePitchError::ScalaParseError("invalid integer ratio"))?;
        if steps <= 1 {
            return Err(TruePitchError::ScalaParseError(
                "integer pitch step must be greater than 1",
            ));
        }
        exact_f64(steps)
    }
}

impl ScalaScale {
    /// Parses the text of a `.scl` file.
    ///
    /// Blank lines and lines starting with `!` are ignored, and so is anything
    /// after a `!` on a pitch line. The first line is a description, the
    /// second is the note count `N`, and then come exactly `N` pitches. Each
    /// pitch is a ratio (`3/2`), a whole number (`2`, meaning `2/1`), or a
    /// value in cents (anything containing a `.`, such as `701.955`). Every
    /// pitch must be above 1/1 and above the one before it.
    ///
    /// # Errors
    ///
    /// `ScalaParseError`, with a message saying what was wrong: a missing or
    /// zero note count, too few or too many pitches, an unreadable or
    /// out-of-range pitch, or pitches that do not ascend.
    pub fn parse(input: &str) -> Result<Self, TruePitchError> {
        let mut content_lines = input.lines().filter_map(|raw| {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('!') {
                None
            } else {
                Some(trimmed)
            }
        });

        let desc_raw = content_lines
            .next()
            .ok_or(TruePitchError::ScalaParseError("missing description line"))?;
        let description = strip_comment(desc_raw).trim().to_owned();

        let count_line = content_lines
            .next()
            .ok_or(TruePitchError::ScalaParseError("missing note count line"))?;
        let count_token = first_token(count_line)
            .ok_or(TruePitchError::ScalaParseError("missing note count token"))?;
        let expected_notes: usize = count_token
            .parse()
            .map_err(|_| TruePitchError::ScalaParseError("invalid note count"))?;

        if expected_notes == 0 {
            return Err(TruePitchError::ScalaParseError(
                "note count must be at least 1",
            ));
        }

        let mut ratios = Vec::with_capacity(expected_notes);
        let mut prev_ratio = 1.0_f64;

        for _ in 0..expected_notes {
            let entry_line = content_lines.next().ok_or(TruePitchError::ScalaParseError(
                "fewer pitch entries than declared note count",
            ))?;
            let token = first_token(entry_line)
                .ok_or(TruePitchError::ScalaParseError("missing pitch entry token"))?;
            let ratio = parse_pitch_token(token)?;

            if ratio <= prev_ratio {
                return Err(TruePitchError::ScalaParseError(
                    "scale ratios must be strictly ascending",
                ));
            }

            ratios.push(ratio);
            prev_ratio = ratio;
        }

        if content_lines.next().is_some() {
            return Err(TruePitchError::ScalaParseError(
                "extra non-comment lines beyond declared note count",
            ));
        }

        Ok(Self {
            description,
            ratios,
        })
    }

    /// The description line from the file, trimmed. May be empty.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// How many pitches the scale declares, including the period.
    pub fn num_notes(&self) -> usize {
        self.ratios.len()
    }

    /// The last ratio: the interval after which the scale repeats.
    pub fn period_ratio(&self) -> f64 {
        self.ratios.last().copied().unwrap_or(2.0)
    }

    /// Finds the scale degree nearest to `freq_hz`, taking `root_hz` as
    /// degree 0. Performs no heap allocation.
    ///
    /// # Errors
    ///
    /// `InvalidArgument` if `freq_hz` or `root_hz` is not finite and positive.
    pub fn evaluate(&self, freq_hz: f64, root_hz: f64) -> Result<ScaleMatch, TruePitchError> {
        if !freq_hz.is_finite() || freq_hz <= 0.0 {
            return Err(TruePitchError::InvalidArgument(
                "freq_hz must be finite and greater than 0.0",
            ));
        }
        if !root_hz.is_finite() || root_hz <= 0.0 {
            return Err(TruePitchError::InvalidArgument(
                "root_hz must be finite and greater than 0.0",
            ));
        }
        if self.ratios.is_empty() {
            return Err(TruePitchError::ScalaParseError("scale has no ratios"));
        }

        let period_ratio = self.period_ratio();
        let period_cents = CENTS_PER_OCTAVE * period_ratio.log2();
        if !period_cents.is_finite() || period_cents <= 0.0 {
            return Err(TruePitchError::ScalaParseError(
                "scale period cents must be finite and positive",
            ));
        }

        let raw_cents = CENTS_PER_OCTAVE * (freq_hz / root_hz).log2();
        let octave_index = (raw_cents / period_cents).floor();
        let folded_cents = (raw_cents - octave_index * period_cents).clamp(0.0, period_cents);

        // Candidate 0 is the root (1/1, 0 cents). The last ratio is the period
        // itself, which is degree 0 of the next period, so it is tried below
        // as the wrap candidate and is not a step of its own.
        let steps = self
            .ratios
            .split_last()
            .map(|(_, rest)| rest)
            .unwrap_or_default();
        let mut best_degree = 0_usize;
        let mut best_ratio = 1.0_f64;
        let mut best_abs_diff = folded_cents.abs();

        for (idx, &ratio) in steps.iter().enumerate() {
            let step_cents = CENTS_PER_OCTAVE * ratio.log2();
            let diff = (folded_cents - step_cents).abs();
            if diff < best_abs_diff {
                best_abs_diff = diff;
                best_degree = idx + 1;
                best_ratio = ratio;
            }
        }

        // Candidate wrapping to period top (equivalent to degree 0 in the next octave).
        let wrap_diff = (period_cents - folded_cents).abs();
        if wrap_diff < best_abs_diff {
            best_degree = 0;
            best_ratio = period_ratio;
        }

        let octave_multiplier = period_ratio.powf(octave_index);
        let target_hz = root_hz * octave_multiplier * best_ratio;
        let cents_offset = CENTS_PER_OCTAVE * (freq_hz / target_hz).log2();

        Ok(ScaleMatch {
            degree: best_degree,
            target_hz,
            cents_offset,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_scl_with_ratios_cents_integer_and_comments() -> Result<(), &'static str> {
        let scl = r#"
! Test scale with comments
Just Five-Limit Fragment
 4
! step 1: major second
9/8
! step 2: major third in cents
386.3137 ! 5/4
3/2 major fifth
2 ! octave as bare integer
"#;
        let scale = ScalaScale::parse(scl).map_err(|_| "expected valid ScalaScale::parse")?;
        if scale.description() != "Just Five-Limit Fragment" {
            return Err("unexpected scale description");
        }
        if scale.num_notes() != 4 {
            return Err("unexpected note count");
        }
        if (scale.period_ratio() - 2.0).abs() > 1e-12 {
            return Err("unexpected period ratio");
        }
        Ok(())
    }

    #[test]
    fn rejects_malformed_scl_inputs() -> Result<(), &'static str> {
        let bad_scales = [
            "",
            "! only comments",
            "No count line",
            "Title\n0\n3/2\n",
            "Title\n2\n3/2\n",
            "Title\n1\n3/2\n2/1\n",
            "Title\n2\n3/2\n5/4\n",
            "Title\n2\n5/4\n3/4\n",
            "Title\n1\n0/1\n",
            "Title\n1\n1/2\n",
            "Title\n1\n1\n",
            "Title\n1\n-50.0\n",
            "Title\n1\nnan\n",
        ];

        for raw in bad_scales {
            match ScalaScale::parse(raw) {
                Err(TruePitchError::ScalaParseError(_)) => {}
                _ => return Err("expected ScalaParseError for malformed scale"),
            }
        }
        Ok(())
    }

    const TWELVE_TET: &str =
        "12-TET\n12\n100.0\n200.0\n300.0\n400.0\n500.0\n600.0\n700.0\n800.0\n900.0\n1000.0\n1100.0\n1200.0\n";

    #[test]
    fn a_pitch_just_flat_of_the_octave_is_degree_zero_not_degree_twelve(
    ) -> Result<(), TruePitchError> {
        let scale = ScalaScale::parse(TWELVE_TET)?;
        for cents in [-30.0_f64, -10.0, -1.0, 0.0, 1.0, 10.0, 30.0] {
            let m = scale.evaluate(880.0 * (cents / 1200.0).exp2(), 440.0)?;
            assert_eq!(m.degree, 0, "{cents:+} cents around 880 Hz");
            assert!((m.target_hz - 880.0).abs() < 1e-6, "{cents:+} cents: {m:?}");
            assert!(
                (m.cents_offset - cents).abs() < 1e-6,
                "{cents:+} cents: {m:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn degree_is_always_below_the_note_count() -> Result<(), TruePitchError> {
        let five_note = "Pentatonic\n5\n9/8\n5/4\n3/2\n5/3\n2/1\n";
        let bohlen_pierce = "BP\n3\n9/7\n7/3\n3\n";
        for text in [TWELVE_TET, five_note, bohlen_pierce] {
            let scale = ScalaScale::parse(text)?;
            // Sweep several periods in 7-cent steps, so every region is hit.
            for step in -400_i32..=400 {
                let hz = 440.0 * (f64::from(step * 7) / 1200.0).exp2();
                let m = scale.evaluate(hz, 440.0)?;
                assert!(
                    m.degree < scale.num_notes(),
                    "{}: {hz} Hz gave degree {} of {}",
                    scale.description(),
                    m.degree,
                    scale.num_notes()
                );
            }
        }
        Ok(())
    }

    #[test]
    fn rejects_integers_too_large_for_an_exact_ratio() {
        let too_big = "Title\n1\n18014398509481985/9007199254740993\n";
        assert!(matches!(
            ScalaScale::parse(too_big),
            Err(TruePitchError::ScalaParseError(msg)) if msg.contains("too large")
        ));
    }

    #[test]
    fn exact_f64_is_exact_up_to_two_to_the_53() {
        assert_eq!(exact_f64(0), Ok(0.0));
        assert_eq!(exact_f64(3), Ok(3.0));
        assert_eq!(exact_f64(1 << 32), Ok(4_294_967_296.0));
        assert_eq!(exact_f64(MAX_EXACT_INTEGER), Ok(9_007_199_254_740_992.0));
        assert!(exact_f64(MAX_EXACT_INTEGER + 1).is_err());
    }

    #[test]
    fn evaluates_pitch_across_octaves_and_cents_offset() -> Result<(), &'static str> {
        let scl = "12-TET\n12\n100.0\n200.0\n300.0\n400.0\n500.0\n600.0\n700.0\n800.0\n900.0\n1000.0\n1100.0\n1200.0\n";
        let scale = ScalaScale::parse(scl).map_err(|_| "expected 12-TET parse to succeed")?;

        // Exact A4 at 440 Hz with root A4 = 440 Hz -> degree 0, ~0 cents offset.
        let exact = scale
            .evaluate(440.0, 440.0)
            .map_err(|_| "expected evaluate to succeed")?;
        if exact.degree != 0 {
            return Err("expected degree 0 for exact root");
        }
        if exact.cents_offset.abs() > 1e-6 {
            return Err("expected ~0 cents offset for exact root");
        }

        // One octave above (880 Hz) with +15 cents sharp: nearest degree is 0 (880 Hz), offset ~ +15.0 cents.
        let sharp_octave = 880.0 * (15.0_f64 / 1200.0).exp2();
        let m_sharp = scale
            .evaluate(sharp_octave, 440.0)
            .map_err(|_| "expected sharp octave evaluate to succeed")?;
        if m_sharp.degree != 0 {
            return Err("expected degree 0 for octave-folded pitch");
        }
        if (m_sharp.target_hz - 880.0).abs() > 1e-6 {
            return Err("unexpected target_hz for octave-folded pitch");
        }
        if (m_sharp.cents_offset - 15.0).abs() > 1e-6 {
            return Err("unexpected cents_offset for +15 cents pitch");
        }

        // Invalid input frequencies must fail with InvalidArgument.
        match scale.evaluate(0.0, 440.0) {
            Err(TruePitchError::InvalidArgument(_)) => {}
            _ => return Err("expected InvalidArgument for zero freq_hz"),
        }
        match scale.evaluate(440.0, -10.0) {
            Err(TruePitchError::InvalidArgument(_)) => {}
            _ => return Err("expected InvalidArgument for negative root_hz"),
        }

        Ok(())
    }
}
