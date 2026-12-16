//! Analyzer settings and the bounds they must stay within.
//!
//! `validate` is the single gate: anything that passes it is safe for the
//! rest of the crate to use without re-checking.

use crate::TruePitchError;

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

/// Settings for one `DspAnalyzer`. Call [`AnalyzerConfig::validate`] (or let
/// `DspAnalyzer::new` do it) before use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalyzerConfig {
    /// Audio sample rate, in `[8000, 192000]` Hz.
    pub sample_rate_hz: f64,
    /// Samples per analysis frame: a power of two in `[256, 16384]`. Longer
    /// frames resolve pitch more finely (bin width is `sample_rate_hz /
    /// frame_size`) but react more slowly.
    pub frame_size: usize,
    /// Lowest fundamental to search for, in Hz. Must be above 0.
    pub min_freq_hz: f64,
    /// Highest fundamental to search for, in Hz. Must be above `min_freq_hz`
    /// and below Nyquist (`sample_rate_hz / 2`).
    pub max_freq_hz: f64,
    /// How many harmonics to look for, in `[3, 16]`.
    pub max_partials: usize,
    /// Frames quieter than this RMS level are skipped, in dBFS. Must be below 0.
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
    /// Checks every field against the bounds documented on the struct.
    ///
    /// # Errors
    ///
    /// `InvalidConfig`, naming the first field that is out of range. `NaN`
    /// and infinities are out of range for every float field.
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
}
