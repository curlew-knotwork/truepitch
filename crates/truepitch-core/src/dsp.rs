//! The analysis pipeline: from one frame of audio samples to a tuner reading.
//!
//! A frame is windowed and transformed, then passes through four stages. Each
//! stage has its own file and knows nothing about the others except the values
//! it receives:
//!
//! | Stage | File | In | Out |
//! |---|---|---|---|
//! | 1. rough pitch, with an alias guard | `seed` | `Spectrum` | a seed frequency |
//! | 2. find the partials | `partials` | `Spectrum`, seed | `PartialPeak`s |
//! | 3. fit the stiffness curve | `fit` | `PartialPeak`s | `InharmonicityEstimate` |
//! | 4. place it on a scale | `tuner` | estimate, scale | `TunerReading` |
//!
//! Around them: `analyzer` owns the FFT plan, window and buffers and runs the
//! stages in order; `spectrum` is the read-only view of one frame's magnitudes
//! that stages 1 and 2 share; `types` holds the values passed between stages;
//! `numeric` holds the checked number conversions.
//!
//! The per-frame path allocates nothing. See `SPEC.md` section 5 for the exact
//! rules each stage follows.

mod analyzer;
mod fit;
mod numeric;
mod partials;
mod seed;
mod spectrum;
mod tuner;
mod types;

pub use analyzer::DspAnalyzer;
pub use fit::estimate_inharmonicity;
pub use tuner::evaluate_tuner;
pub use types::{FrameAnalysis, InharmonicityEstimate, PartialPeak, TunerReading};

/// Fewest partials a frame must yield, and fewest peaks a candidate must find
/// to be believed. Three is the smallest count that can show whether the
/// overtones follow a stiff string's curve.
const MIN_VALID_PARTIALS: usize = 3;
