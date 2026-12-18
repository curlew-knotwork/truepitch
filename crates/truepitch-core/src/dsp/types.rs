//! The values the analysis stages hand to each other, and finally to the caller.
//!
//! They are plain `Copy` data with public fields, so no stage needs to know how
//! another works: the partial search produces `PartialPeak`s, the fit turns them
//! into an `InharmonicityEstimate`, the scale match turns that into a
//! `TunerReading`, and `FrameAnalysis` reports on the frame as a whole.

/// Extracted spectral partial peak on a single frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartialPeak {
    /// 1-based partial/harmonic index (`1..=config.max_partials`).
    pub harmonic_number: usize,
    /// Parabolically interpolated peak frequency in Hz.
    pub frequency_hz: f64,
    /// Window-compensated linear spectral magnitude at the peak bin.
    pub amplitude: f64,
}

/// Summary metrics and partial count returned for a processed frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameAnalysis {
    /// Root-mean-square frame level in dBFS.
    pub rms_db: f64,
    /// Initial fundamental frequency seed from log-magnitude HPS in Hz.
    pub f0_seed_hz: f64,
    /// Number of valid peaks written to the caller's `partials_out` slice.
    pub partial_count: usize,
}

/// Refined fundamental frequency and string inharmonicity coefficient `B`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InharmonicityEstimate {
    /// Refined fundamental frequency `f0` in Hz.
    pub f0_hz: f64,
    /// Dimensionless string stiffness inharmonicity coefficient `B` (`>= 0.0`).
    pub inharmonicity_b: f64,
    /// Number of valid positive-amplitude partials included in the regression.
    pub partials_used: usize,
}

/// Unified refined pitch, string inharmonicity, and scale evaluation result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TunerReading {
    /// Refined fundamental frequency `f0` in Hz.
    pub f0_hz: f64,
    /// Estimated string stiffness coefficient `B` (`>= 0.0`).
    pub inharmonicity_b: f64,
    /// Number of partials included in the inharmonicity regression.
    pub partials_used: usize,
    /// Matched scale degree index (`0` denotes root / period wrap).
    pub degree: usize,
    /// Target pitch frequency in Hz for the matched scale degree.
    pub target_hz: f64,
    /// Signed pitch deviation in cents relative to `target_hz`.
    pub cents_offset: f64,
}
