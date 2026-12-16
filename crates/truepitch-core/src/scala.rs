use crate::TruePitchError;

const CENTS_PER_OCTAVE: f64 = 1_200.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleMatch {
    pub degree: usize,
    pub target_hz: f64,
    pub cents_offset: f64,
}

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

        let ratio = (num as f64) / (den as f64);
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
        Ok(steps as f64)
    }
}

impl ScalaScale {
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

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn num_notes(&self) -> usize {
        self.ratios.len()
    }

    pub fn period_ratio(&self) -> f64 {
        self.ratios.last().copied().unwrap_or(2.0)
    }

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

        // Candidate 0 corresponds to root (1/1 -> 0.0 cents).
        let mut best_degree = 0_usize;
        let mut best_ratio = 1.0_f64;
        let mut best_abs_diff = folded_cents.abs();

        for (idx, &ratio) in self.ratios.iter().enumerate() {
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
