//! Regression guard for the accuracy documented in `SPEC.md` section 4.1.
//!
//! Each case is a clean (noiseless) synthetic stiff string analysed with a
//! 16384-sample frame. The bounds sit just above the measured worst case, so
//! they catch a real loss of accuracy without pretending to be a target.

mod common;

use common::{empty_partials, fill_stiff_string};
use truepitch_core::{AnalyzerConfig, DspAnalyzer};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NOTES_HZ: [f64; 7] = [82.41, 110.0, 146.83, 196.0, 246.94, 329.63, 440.0];
const STIFFNESS_B: [f64; 3] = [0.0, 0.0003, 0.001];
const PARTIAL_AMPS: [f64; 8] = [0.30, 0.25, 0.20, 0.15, 0.10, 0.08, 0.06, 0.04];

/// Worst `f0` error, in cents, over every note and stiffness above.
/// Any frame that fails to analyse fails the test with its error.
fn worst_error_cents(sample_rate_hz: f64) -> Result<f64, Box<dyn std::error::Error>> {
    let cfg = AnalyzerConfig {
        sample_rate_hz,
        frame_size: 16384,
        min_freq_hz: 40.0,
        max_freq_hz: 1500.0,
        max_partials: 8,
        noise_floor_db: -65.0,
    };
    let mut analyzer = DspAnalyzer::new(cfg)?;
    let mut samples = vec![0.0_f64; cfg.frame_size];
    let mut partials = empty_partials(cfg.max_partials);

    let mut worst = 0.0_f64;
    for &b in &STIFFNESS_B {
        for &f0 in &NOTES_HZ {
            fill_stiff_string(&mut samples, sample_rate_hz, f0, b, &PARTIAL_AMPS)?;
            let (_, estimate) = analyzer.analyze_frame(&samples, &mut partials)?;
            let error_cents = (1200.0 * (estimate.f0_hz / f0).log2()).abs();
            worst = worst.max(error_cents);
        }
    }
    Ok(worst)
}

#[test]
fn f0_error_at_44100_hz_stays_under_one_and_a_half_cents() -> TestResult {
    // Measured worst case: 1.21 cents.
    let worst = worst_error_cents(44_100.0)?;
    assert!(worst < 1.5, "worst error {worst:.2} cents");
    Ok(())
}

#[test]
fn f0_error_at_48000_hz_stays_under_two_cents() -> TestResult {
    // Measured worst case: 1.75 cents.
    let worst = worst_error_cents(48_000.0)?;
    assert!(worst < 2.0, "worst error {worst:.2} cents");
    Ok(())
}
