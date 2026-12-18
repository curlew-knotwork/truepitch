#![forbid(unsafe_code)]

//! Browser bindings for `truepitch-core`.
//!
//! `TruePitchSession` is the plain Rust session: one analyzer, one scale and
//! one reusable partials buffer. `WasmPitchSession` wraps it for JavaScript
//! (wasm32 only) and keeps the last reading in plain fields, because
//! `wasm-bindgen` cannot return a struct without allocating per frame.
//!
//! No DSP or scale maths lives here.

use truepitch_core::{
    AnalyzerConfig, DspAnalyzer, FrameAnalysis, PartialPeak, ScalaScale, TruePitchError,
    TunerReading,
};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// An analyzer, a scale and the buffers they share, ready to process frames.
///
/// Everything is allocated in [`TruePitchSession::new`]; `process_frame` does
/// not allocate.
pub struct TruePitchSession {
    analyzer: DspAnalyzer,
    scale: ScalaScale,
    partials_scratch: Vec<PartialPeak>,
}

impl TruePitchSession {
    /// Builds a session from an analyzer configuration and the text of a
    /// Scala `.scl` file.
    ///
    /// # Errors
    ///
    /// `InvalidConfig` if `config` is out of range, `ScalaParseError` if
    /// `scl_contents` is not a valid scale.
    pub fn new(config: AnalyzerConfig, scl_contents: &str) -> Result<Self, TruePitchError> {
        let analyzer = DspAnalyzer::new(config)?;
        let scale = ScalaScale::parse(scl_contents)?;
        let empty_peak = PartialPeak {
            harmonic_number: 0,
            frequency_hz: 0.0,
            amplitude: 0.0,
        };
        Ok(Self {
            analyzer,
            scale,
            partials_scratch: vec![empty_peak; config.max_partials],
        })
    }

    /// Analyses one frame of `frame_size` samples and matches its pitch
    /// against the scale, with `root_hz` as degree 0.
    ///
    /// # Errors
    ///
    /// Any error from `DspAnalyzer::analyze_and_tune`. A quiet frame is
    /// `SignalBelowNoiseFloor`, which callers should treat as silence rather
    /// than failure.
    pub fn process_frame(
        &mut self,
        samples: &[f64],
        root_hz: f64,
    ) -> Result<(FrameAnalysis, TunerReading), TruePitchError> {
        self.analyzer
            .analyze_and_tune(samples, &mut self.partials_scratch, &self.scale, root_hz)
    }
}

// `wasm_bindgen` expands an enum into code that compares floats. That code is
// generated, so the lint is allowed for this module only.
#[allow(clippy::float_cmp)]
mod outcome {
    use super::TruePitchError;
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen::prelude::*;

    /// What one call to `process_frame` found.
    ///
    /// The first two outcomes are ordinary: a string that is decaying, or a room
    /// that is quiet, produces them all the time. They are values, not errors, so
    /// JavaScript never has to read an error message to tell them apart.
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum FrameOutcome {
        /// A pitch was found. Read it from the session's getters.
        Reading,
        /// The frame is below the noise floor.
        Quiet,
        /// There is sound, but no usable pitch in it: too few partials, a fit
        /// that is not physical, or partials that do not fit one string (noise).
        Unstable,
    }

    impl FrameOutcome {
        /// Maps the errors that just mean "no pitch this frame" to an outcome.
        /// Any other error is a real fault and returns `None`.
        pub fn from_error(err: &TruePitchError) -> Option<Self> {
            match err {
                TruePitchError::SignalBelowNoiseFloor { .. } => Some(Self::Quiet),
                TruePitchError::InsufficientPartials { .. }
                | TruePitchError::UnphysicalInharmonicity { .. }
                | TruePitchError::PoorFit { .. } => Some(Self::Unstable),
                _ => None,
            }
        }
    }
}

pub use outcome::FrameOutcome;

#[cfg(target_arch = "wasm32")]
fn core_error_to_js(err: TruePitchError) -> JsValue {
    JsValue::from_str(&err.to_string())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub struct WasmPitchSession {
    session: TruePitchSession,
    f0_hz: f64,
    inharmonicity_b: f64,
    target_hz: f64,
    cents_offset: f64,
    degree: usize,
    partials_used: usize,
    rms_db: f64,
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
impl WasmPitchSession {
    #[wasm_bindgen(constructor)]
    pub fn new(
        sample_rate_hz: f64,
        frame_size: usize,
        min_freq_hz: f64,
        max_freq_hz: f64,
        max_partials: usize,
        noise_floor_db: f64,
        scl_contents: &str,
    ) -> Result<WasmPitchSession, JsValue> {
        let config = AnalyzerConfig {
            sample_rate_hz,
            frame_size,
            min_freq_hz,
            max_freq_hz,
            max_partials,
            noise_floor_db,
        };
        let session = TruePitchSession::new(config, scl_contents).map_err(core_error_to_js)?;
        Ok(Self {
            session,
            f0_hz: 0.0,
            inharmonicity_b: 0.0,
            target_hz: 0.0,
            cents_offset: 0.0,
            degree: 0,
            partials_used: 0,
            rms_db: f64::NEG_INFINITY,
        })
    }

    /// Analyses `samples` in place, without copying them.
    ///
    /// Returns [`FrameOutcome::Reading`] when a pitch was found; the getters
    /// then hold it. `Quiet` and `Unstable` mean no pitch this frame, and are
    /// not errors. Throws only for a real fault, such as a wrong frame length,
    /// with a readable message.
    pub fn process_frame(
        &mut self,
        samples: &[f64],
        root_hz: f64,
    ) -> Result<FrameOutcome, JsValue> {
        match self.session.process_frame(samples, root_hz) {
            Ok((analysis, reading)) => {
                self.f0_hz = reading.f0_hz;
                self.inharmonicity_b = reading.inharmonicity_b;
                self.target_hz = reading.target_hz;
                self.cents_offset = reading.cents_offset;
                self.degree = reading.degree;
                self.partials_used = analysis.partial_count;
                self.rms_db = analysis.rms_db;
                Ok(FrameOutcome::Reading)
            }
            Err(err) => {
                let Some(outcome) = FrameOutcome::from_error(&err) else {
                    return Err(core_error_to_js(err));
                };
                self.partials_used = 0;
                if let TruePitchError::SignalBelowNoiseFloor { rms_db, .. } = err {
                    self.rms_db = rms_db;
                }
                Ok(outcome)
            }
        }
    }

    #[wasm_bindgen(getter)]
    pub fn f0_hz(&self) -> f64 {
        self.f0_hz
    }

    #[wasm_bindgen(getter)]
    pub fn inharmonicity_b(&self) -> f64 {
        self.inharmonicity_b
    }

    #[wasm_bindgen(getter)]
    pub fn target_hz(&self) -> f64 {
        self.target_hz
    }

    #[wasm_bindgen(getter)]
    pub fn cents_offset(&self) -> f64 {
        self.cents_offset
    }

    #[wasm_bindgen(getter)]
    pub fn degree(&self) -> usize {
        self.degree
    }

    #[wasm_bindgen(getter)]
    pub fn partials_used(&self) -> usize {
        self.partials_used
    }

    #[wasm_bindgen(getter)]
    pub fn rms_db(&self) -> f64 {
        self.rms_db
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_and_unstable_frames_are_outcomes_not_faults() {
        let quiet = TruePitchError::SignalBelowNoiseFloor {
            rms_db: -80.0,
            floor_db: -65.0,
        };
        let few = TruePitchError::InsufficientPartials {
            found: 1,
            required: 3,
        };
        let unphysical = TruePitchError::UnphysicalInharmonicity { b: 0.5 };
        let poor_fit = TruePitchError::PoorFit { residual: 0.05 };
        assert_eq!(FrameOutcome::from_error(&quiet), Some(FrameOutcome::Quiet));
        assert_eq!(
            FrameOutcome::from_error(&poor_fit),
            Some(FrameOutcome::Unstable)
        );
        assert_eq!(FrameOutcome::from_error(&few), Some(FrameOutcome::Unstable));
        assert_eq!(
            FrameOutcome::from_error(&unphysical),
            Some(FrameOutcome::Unstable)
        );
    }

    #[test]
    fn real_faults_are_not_outcomes() {
        let faults = [
            TruePitchError::NonFiniteInput,
            TruePitchError::FrameLengthMismatch {
                expected: 16384,
                actual: 128,
            },
            TruePitchError::InvalidArgument("root_hz must be finite and greater than 0.0"),
            TruePitchError::InvalidConfig("frame_size"),
            TruePitchError::ScalaParseError("bad"),
        ];
        for fault in faults {
            assert_eq!(FrameOutcome::from_error(&fault), None, "{fault}");
        }
    }
}
