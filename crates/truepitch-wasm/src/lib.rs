#![forbid(unsafe_code)]

use truepitch_core::{
    AnalyzerConfig, DspAnalyzer, FrameAnalysis, PartialPeak, ScalaScale, TruePitchError,
    TunerReading,
};

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

/// Outcome of processing one audio frame without allocating on below-noise-floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameStatus {
    /// A valid pitch and scale reading was produced and stored.
    Detected,
    /// Input signal fell below the configured noise floor; no reading emitted.
    BelowNoiseFloor,
}

/// Thin session wrapper around `DspAnalyzer` and `ScalaScale`.
///
/// Delegates windowing and DSP directly to `DspAnalyzer` without allocating a
/// secondary frame buffer or partial-peak scratch buffer per frame.
pub struct TruePitchSession {
    analyzer: DspAnalyzer,
    scale: ScalaScale,
    partials_scratch: Vec<PartialPeak>,
    latest: Option<TunerReading>,
    latest_analysis: Option<FrameAnalysis>,
}

pub type PitchSession = TruePitchSession;

impl TruePitchSession {
    /// Constructs a session from an `AnalyzerConfig` and `.scl` scale definition.
    pub fn new(config: AnalyzerConfig, scl_contents: &str) -> Result<Self, TruePitchError> {
        config.validate()?;
        let peak_cap = config.max_partials.max(1);
        let scale = ScalaScale::parse(scl_contents)?;
        let analyzer = DspAnalyzer::new(config)?;
        let empty_peak = PartialPeak {
            harmonic_number: 0,
            frequency_hz: 0.0,
            amplitude: 0.0,
        };
        Ok(Self {
            analyzer,
            scale,
            partials_scratch: vec![empty_peak; peak_cap],
            latest: None,
            latest_analysis: None,
        })
    }

    /// Processes `samples` directly in `DspAnalyzer` and returns `(FrameAnalysis, TunerReading)`.
    pub fn process_frame(
        &mut self,
        samples: &[f64],
        root_hz: f64,
    ) -> Result<(FrameAnalysis, TunerReading), TruePitchError> {
        let (analysis, reading) = self.analyzer.analyze_and_tune(
            samples,
            &mut self.partials_scratch,
            &self.scale,
            root_hz,
        )?;
        self.latest = Some(reading);
        self.latest_analysis = Some(analysis);
        Ok((analysis, reading))
    }

    /// Processes `samples` without allocating on `SignalBelowNoiseFloor`.
    pub fn try_process_frame(
        &mut self,
        samples: &[f64],
        root_hz: f64,
    ) -> Result<FrameStatus, TruePitchError> {
        match self.process_frame(samples, root_hz) {
            Ok(_) => Ok(FrameStatus::Detected),
            Err(TruePitchError::SignalBelowNoiseFloor { .. }) => Ok(FrameStatus::BelowNoiseFloor),
            Err(other) => Err(other),
        }
    }

    /// Borrows the most recent `TunerReading`, if one has been detected.
    pub fn latest_reading(&self) -> Option<&TunerReading> {
        self.latest.as_ref()
    }

    /// Borrows the most recent `FrameAnalysis`, if one has been detected.
    pub fn latest_analysis(&self) -> Option<&FrameAnalysis> {
        self.latest_analysis.as_ref()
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
