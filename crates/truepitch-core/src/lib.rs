#![forbid(unsafe_code)]

use std::error::Error;
use std::fmt;

mod dsp;
pub use dsp::{DspAnalyzer, FrameAnalysis, InharmonicityEstimate, PartialPeak, TunerReading, estimate_inharmonicity, evaluate_tuner};

const DEFAULT_SAMPLE_RATE_HZ: f64 = 48_000.0;
const DEFAULT_FRAME_SIZE: usize = 4_096;
const DEFAULT_MIN_FREQ_HZ: f64 = 50.0;
const DEFAULT_MAX_FREQ_HZ: f64 = 2_000.0;
const DEFAULT_MAX_PARTIALS: usize = 8;
const DEFAULT_NOISE_FLOOR_DB: f64 = -60.0;

const MIN_SAMPLE_RATE_HZ: f64 = 8_000.0;
const MAX_SAMPLE_RATE_HZ: f64 = 192_000.0;
const MIN_FRAME_SIZE: usize = 256;
const MAX_FRAME_SIZE: usize = 16_384;
const MIN_PARTIALS: usize = 3;
const MAX_PARTIALS: usize = 16;

const CENTS_PER_OCTAVE: f64 = 1_200.0;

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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalyzerConfig {
    pub sample_rate_hz: f64,
    pub frame_size: usize,
    pub min_freq_hz: f64,
    pub max_freq_hz: f64,
    pub max_partials: usize,
    pub noise_floor_db: f64,
}

impl Default for AnalyzerConfig {
    fn default() -> Self {
        Self {
            sample_rate_hz: DEFAULT_SAMPLE_RATE_HZ,
            frame_size: DEFAULT_FRAME_SIZE,
            min_freq_hz: DEFAULT_MIN_FREQ_HZ,
            max_freq_hz: DEFAULT_MAX_FREQ_HZ,
            max_partials: DEFAULT_MAX_PARTIALS,
            noise_floor_db: DEFAULT_NOISE_FLOOR_DB,
        }
    }
}

impl AnalyzerConfig {
    pub fn validate(&self) -> Result<(), TruePitchError> {
        if !self.sample_rate_hz.is_finite()
            || self.sample_rate_hz < MIN_SAMPLE_RATE_HZ
            || self.sample_rate_hz > MAX_SAMPLE_RATE_HZ
        {
            return Err(TruePitchError::InvalidConfig(
                "sample_rate_hz must be finite and within [8000.0, 192000.0]",
            ));
        }

        if self.frame_size < MIN_FRAME_SIZE
            || self.frame_size > MAX_FRAME_SIZE
            || !self.frame_size.is_power_of_two()
        {
            return Err(TruePitchError::InvalidConfig(
                "frame_size must be a power of two within [256, 16384]",
            ));
        }

        if !self.min_freq_hz.is_finite() || self.min_freq_hz <= 0.0 {
            return Err(TruePitchError::InvalidConfig(
                "min_freq_hz must be finite and greater than 0.0",
            ));
        }

        if !self.max_freq_hz.is_finite() || self.max_freq_hz <= self.min_freq_hz {
            return Err(TruePitchError::InvalidConfig(
                "max_freq_hz must be finite and greater than min_freq_hz",
            ));
        }

        let nyquist_hz = self.sample_rate_hz * 0.5;
        if self.max_freq_hz >= nyquist_hz {
            return Err(TruePitchError::InvalidConfig(
                "max_freq_hz must be strictly less than Nyquist (sample_rate_hz / 2.0)",
            ));
        }

        if self.max_partials < MIN_PARTIALS || self.max_partials > MAX_PARTIALS {
            return Err(TruePitchError::InvalidConfig(
                "max_partials must be within [3, 16]",
            ));
        }

        if !self.noise_floor_db.is_finite() || self.noise_floor_db >= 0.0 {
            return Err(TruePitchError::InvalidConfig(
                "noise_floor_db must be finite and strictly less than 0.0 dBFS",
            ));
        }

        Ok(())
    }
}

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
            return Err(TruePitchError::ScalaParseError(
                "ratio evaluation invalid",
            ));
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
            return Err(TruePitchError::InvalidConfig(
                "freq_hz must be finite and greater than 0.0",
            ));
        }
        if !root_hz.is_finite() || root_hz <= 0.0 {
            return Err(TruePitchError::InvalidConfig(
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

    fn assert_is_error<E: Error + fmt::Display + fmt::Debug>(_err: &E) {}

    #[test]
    fn default_config_is_valid() -> Result<(), &'static str> {
        let cfg = AnalyzerConfig::default();
        if cfg.validate().is_err() {
            return Err("expected default AnalyzerConfig to pass validation");
        }
        Ok(())
    }

    #[test]
    fn boundary_configs_are_valid() -> Result<(), &'static str> {
        let lower = AnalyzerConfig {
            sample_rate_hz: MIN_SAMPLE_RATE_HZ,
            frame_size: MIN_FRAME_SIZE,
            min_freq_hz: 1.0,
            max_freq_hz: MIN_SAMPLE_RATE_HZ * 0.5 - 0.01,
            max_partials: MIN_PARTIALS,
            noise_floor_db: -0.01,
        };
        lower
            .validate()
            .map_err(|_| "expected lower boundary config to pass")?;
        if lower.frame_size != MIN_FRAME_SIZE {
            return Err("unexpected lower frame_size");
        }

        let upper = AnalyzerConfig {
            sample_rate_hz: MAX_SAMPLE_RATE_HZ,
            frame_size: MAX_FRAME_SIZE,
            min_freq_hz: 20.0,
            max_freq_hz: MAX_SAMPLE_RATE_HZ * 0.5 - 0.01,
            max_partials: MAX_PARTIALS,
            noise_floor_db: -140.0,
        };
        upper
            .validate()
            .map_err(|_| "expected upper boundary config to pass")?;
        if (upper.sample_rate_hz - MAX_SAMPLE_RATE_HZ).abs() > 1e-9 {
            return Err("unexpected upper sample_rate_hz");
        }

        Ok(())
    }

    #[test]
    fn rejects_invalid_sample_rate_and_non_finite() -> Result<(), &'static str> {
        let cases = [
            AnalyzerConfig {
                sample_rate_hz: 7_999.99,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                sample_rate_hz: 192_000.01,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                sample_rate_hz: f64::NAN,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                sample_rate_hz: f64::INFINITY,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                sample_rate_hz: f64::NEG_INFINITY,
                ..AnalyzerConfig::default()
            },
        ];

        for cfg in cases {
            match cfg.validate() {
                Err(TruePitchError::InvalidConfig(_)) => {}
                _ => return Err("expected InvalidConfig for sample_rate_hz"),
            }
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_frame_size() -> Result<(), &'static str> {
        let cases = [128_usize, 32_768_usize, 0_usize, 1_000_usize, 3_000_usize];
        for frame_size in cases {
            let cfg = AnalyzerConfig {
                frame_size,
                ..AnalyzerConfig::default()
            };
            match cfg.validate() {
                Err(TruePitchError::InvalidConfig(_)) => {}
                _ => return Err("expected InvalidConfig for frame_size"),
            }
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_frequency_bounds_partials_and_noise_floor() -> Result<(), &'static str> {
        let invalid_configs = [
            AnalyzerConfig {
                min_freq_hz: 0.0,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                min_freq_hz: -10.0,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                min_freq_hz: f64::NAN,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                min_freq_hz: 2_000.0,
                max_freq_hz: 2_000.0,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                min_freq_hz: 2_500.0,
                max_freq_hz: 2_000.0,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                max_freq_hz: 24_000.0,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                max_freq_hz: f64::INFINITY,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                max_partials: 2,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                max_partials: 17,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                noise_floor_db: 0.0,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                noise_floor_db: 3.0,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                noise_floor_db: f64::NEG_INFINITY,
                ..AnalyzerConfig::default()
            },
            AnalyzerConfig {
                noise_floor_db: f64::NAN,
                ..AnalyzerConfig::default()
            },
        ];

        for cfg in invalid_configs {
            match cfg.validate() {
                Err(TruePitchError::InvalidConfig(_)) => {}
                _ => return Err("expected InvalidConfig"),
            }
        }
        Ok(())
    }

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

        // Invalid input frequencies must fail with InvalidConfig.
        match scale.evaluate(0.0, 440.0) {
            Err(TruePitchError::InvalidConfig(_)) => {}
            _ => return Err("expected InvalidConfig for zero freq_hz"),
        }
        match scale.evaluate(440.0, -10.0) {
            Err(TruePitchError::InvalidConfig(_)) => {}
            _ => return Err("expected InvalidConfig for negative root_hz"),
        }

        Ok(())
    }
}
