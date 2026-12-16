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

    fn assert_rejected(cfg: AnalyzerConfig) {
        let result = cfg.validate();
        assert!(
            matches!(result, Err(TruePitchError::InvalidConfig(_))),
            "expected InvalidConfig for {cfg:?}, got {result:?}"
        );
    }

    #[test]
    fn default_config_is_valid() {
        assert_eq!(AnalyzerConfig::default().validate(), Ok(()));
    }

    #[test]
    fn the_edges_of_every_range_are_valid() {
        let lower = AnalyzerConfig {
            sample_rate_hz: MIN_SAMPLE_RATE_HZ,
            frame_size: MIN_FRAME_SIZE,
            min_freq_hz: 1.0,
            max_freq_hz: MIN_SAMPLE_RATE_HZ * 0.5 - 0.01,
            max_partials: MIN_PARTIALS,
            noise_floor_db: -0.01,
        };
        assert_eq!(lower.validate(), Ok(()), "{lower:?}");

        let upper = AnalyzerConfig {
            sample_rate_hz: MAX_SAMPLE_RATE_HZ,
            frame_size: MAX_FRAME_SIZE,
            min_freq_hz: 20.0,
            max_freq_hz: MAX_SAMPLE_RATE_HZ * 0.5 - 0.01,
            max_partials: MAX_PARTIALS,
            noise_floor_db: -140.0,
        };
        assert_eq!(upper.validate(), Ok(()), "{upper:?}");
    }

    #[test]
    fn rejects_a_bad_sample_rate() {
        for sample_rate_hz in [
            7_999.99,
            192_000.01,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert_rejected(AnalyzerConfig {
                sample_rate_hz,
                ..AnalyzerConfig::default()
            });
        }
    }

    #[test]
    fn rejects_a_frame_size_that_is_not_a_power_of_two_in_range() {
        for frame_size in [0, 128, 1_000, 3_000, 32_768] {
            assert_rejected(AnalyzerConfig {
                frame_size,
                ..AnalyzerConfig::default()
            });
        }
    }

    #[test]
    fn rejects_bad_frequency_bounds() {
        let bad_min = [0.0, -10.0, f64::NAN];
        for min_freq_hz in bad_min {
            assert_rejected(AnalyzerConfig {
                min_freq_hz,
                ..AnalyzerConfig::default()
            });
        }
        // `max` must be above `min` and below Nyquist (24 kHz at the default rate).
        let bad_bounds = [
            (2_000.0, 2_000.0),
            (2_500.0, 2_000.0),
            (50.0, 24_000.0),
            (50.0, f64::INFINITY),
        ];
        for (min_freq_hz, max_freq_hz) in bad_bounds {
            assert_rejected(AnalyzerConfig {
                min_freq_hz,
                max_freq_hz,
                ..AnalyzerConfig::default()
            });
        }
    }

    #[test]
    fn rejects_a_partial_count_outside_3_to_16() {
        for max_partials in [0, 2, 17] {
            assert_rejected(AnalyzerConfig {
                max_partials,
                ..AnalyzerConfig::default()
            });
        }
    }

    #[test]
    fn rejects_a_noise_floor_that_is_not_a_finite_negative_number() {
        for noise_floor_db in [0.0, 3.0, f64::NEG_INFINITY, f64::NAN] {
            assert_rejected(AnalyzerConfig {
                noise_floor_db,
                ..AnalyzerConfig::default()
            });
        }
    }
}
