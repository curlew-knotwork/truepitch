#![forbid(unsafe_code)]

mod config;
mod dsp;
mod error;
mod scala;

pub use config::AnalyzerConfig;
pub use dsp::{
    estimate_inharmonicity, evaluate_tuner, DspAnalyzer, FrameAnalysis, InharmonicityEstimate,
    PartialPeak, TunerReading,
};
pub use error::TruePitchError;
pub use scala::{ScalaScale, ScaleMatch};
