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

#[cfg(target_arch = "wasm32")]
fn core_error_to_js(err: TruePitchError) -> JsValue {
    JsValue::from_str(&format!("{err:?}"))
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub struct WasmPitchSession {
    session: TruePitchSession,
    has_reading: bool,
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
            has_reading: false,
            f0_hz: 0.0,
            inharmonicity_b: 0.0,
            target_hz: 0.0,
            cents_offset: 0.0,
            degree: 0,
            partials_used: 0,
            rms_db: f64::NEG_INFINITY,
        })
    }

    /// Processes `samples` directly without copying into a secondary frame buffer.
    /// Returns `Ok(true)` when a reading was detected, or `Ok(false)` without
    /// allocating when below the noise floor.
    pub fn process_frame(&mut self, samples: &[f64], root_hz: f64) -> Result<bool, JsValue> {
        match self.session.process_frame(samples, root_hz) {
            Ok((analysis, reading)) => {
                self.f0_hz = reading.f0_hz;
                self.inharmonicity_b = reading.inharmonicity_b;
                self.target_hz = reading.target_hz;
                self.cents_offset = reading.cents_offset;
                self.degree = reading.degree;
                self.partials_used = analysis.partial_count;
                self.rms_db = analysis.rms_db;
                self.has_reading = true;
                Ok(true)
            }
            Err(TruePitchError::SignalBelowNoiseFloor { rms_db, .. }) => {
                self.rms_db = rms_db;
                self.partials_used = 0;
                Ok(false)
            }
            Err(err) => Err(core_error_to_js(err)),
        }
    }

    #[wasm_bindgen(getter)]
    pub fn has_reading(&self) -> bool {
        self.has_reading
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
