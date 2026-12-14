#![forbid(unsafe_code)]

use std::error::Error;
use std::fmt;

pub const DEFAULT_SAMPLE_RATE_HZ: f64 = 48_000.0;
pub const DEFAULT_FRAME_SIZE: usize = 4_096;
pub const DEFAULT_MIN_FREQ_HZ: f64 = 50.0;
pub const DEFAULT_MAX_FREQ_HZ: f64 = 2_000.0;
pub const DEFAULT_MAX_PARTIALS: usize = 8;
pub const DEFAULT_NOISE_FLOOR_DB: f64 = -60.0;

pub const MIN_SAMPLE_RATE_HZ: f64 = 8_000.0;
pub const MAX_SAMPLE_RATE_HZ: f64 = 192_000.0;
pub const MIN_FRAME_SIZE: usize = 256;
pub const MAX_FRAME_SIZE: usize = 16_384;
pub const MIN_PARTIALS: usize = 3;
pub const MAX_PARTIALS: usize = 16;

#[derive(Debug, Clone, PartialEq)]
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
    pub fn new(
        sample_rate_hz: f64,
        frame_size: usize,
        min_freq_hz: f64,
        max_freq_hz: f64,
        max_partials: usize,
        noise_floor_db: f64,
    ) -> Result<Self, TruePitchError> {
        let cfg = Self {
            sample_rate_hz,
            frame_size,
            min_freq_hz,
            max_freq_hz,
            max_partials,
            noise_floor_db,
        };
        cfg.validate()?;
        Ok(cfg)
    }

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
        let lower = AnalyzerConfig::new(
            MIN_SAMPLE_RATE_HZ,
            MIN_FRAME_SIZE,
            1.0,
            MIN_SAMPLE_RATE_HZ * 0.5 - 0.01,
            MIN_PARTIALS,
            -0.01,
        )
        .map_err(|_| "expected lower boundary config to pass")?;
        if lower.frame_size != MIN_FRAME_SIZE {
            return Err("unexpected lower frame_size");
        }

        let upper = AnalyzerConfig::new(
            MAX_SAMPLE_RATE_HZ,
            MAX_FRAME_SIZE,
            20.0,
            MAX_SAMPLE_RATE_HZ * 0.5 - 0.01,
            MAX_PARTIALS,
            -140.0,
        )
        .map_err(|_| "expected upper boundary config to pass")?;
        if upper.frame_size != MAX_FRAME_SIZE {
            return Err("unexpected upper frame_size");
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
}
