//! A 5-string bass low B (30.87 Hz) is below the old 40 Hz search limit.
//!
//! `min_freq_hz` must sit below the lowest string you want to tune. The seed
//! search cannot see a note under it, and the alias guard skips candidates
//! under it, so the analyser settles on an overtone and reads the note an
//! octave high, with no error. The web app uses 28 Hz, which is under low B
//! with room to spare for a string tuned a little flat.

mod common;

use common::{empty_partials, fill_stiff_string};
use truepitch_core::{AnalyzerConfig, DspAnalyzer};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const LOW_B_HZ: f64 = 30.868;
/// The limit the web app uses.
const APP_MIN_FREQ_HZ: f64 = 28.0;
/// The limit the app used before low B was supported.
const OLD_MIN_FREQ_HZ: f64 = 40.0;

const STIFFNESS_B: [f64; 3] = [0.0, 0.0002, 0.0006];
/// A clear fundamental, and one rolled off the way a small microphone or
/// speaker does it, so the pitch has to come from the overtones.
const STRONG_AMPS: [f64; 8] = [0.5, 0.4, 0.3, 0.2, 0.15, 0.1, 0.08, 0.06];
const WEAK_AMPS: [f64; 8] = [0.002, 0.03, 0.22, 0.25, 0.20, 0.16, 0.12, 0.09];

fn config(sample_rate_hz: f64, min_freq_hz: f64) -> AnalyzerConfig {
    AnalyzerConfig {
        sample_rate_hz,
        frame_size: 16384,
        min_freq_hz,
        max_freq_hz: 1500.0,
        max_partials: 8,
        noise_floor_db: -65.0,
    }
}

/// `f0` error in cents for one synthetic low B, or the analysis error.
fn low_b_error_cents(
    sample_rate_hz: f64,
    min_freq_hz: f64,
    b: f64,
    amps: &[f64],
) -> Result<f64, Box<dyn std::error::Error>> {
    let cfg = config(sample_rate_hz, min_freq_hz);
    let mut analyzer = DspAnalyzer::new(cfg)?;
    let mut samples = vec![0.0_f64; cfg.frame_size];
    fill_stiff_string(&mut samples, sample_rate_hz, LOW_B_HZ, b, amps)?;
    let mut partials = empty_partials(cfg.max_partials);
    let (_, estimate) = analyzer.analyze_frame(&samples, &mut partials)?;
    Ok(1200.0 * (estimate.f0_hz / LOW_B_HZ).log2())
}

#[test]
fn low_b_is_recovered_with_the_app_limit() -> TestResult {
    for sample_rate_hz in [44_100.0, 48_000.0] {
        for b in STIFFNESS_B {
            for (name, amps) in [("strong", &STRONG_AMPS), ("weak", &WEAK_AMPS)] {
                let error = low_b_error_cents(sample_rate_hz, APP_MIN_FREQ_HZ, b, amps)?;
                assert!(
                    error.abs() < 2.5,
                    "{name} fundamental, {sample_rate_hz} Hz, B {b}: {error:+.2} cents"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_limit_above_the_note_reads_it_an_octave_high() -> TestResult {
    // This pins why the limit matters. It is not a behaviour to rely on.
    for sample_rate_hz in [44_100.0, 48_000.0] {
        let error = low_b_error_cents(sample_rate_hz, OLD_MIN_FREQ_HZ, 0.0, &STRONG_AMPS)?;
        assert!(
            (error - 1200.0).abs() < 10.0,
            "{sample_rate_hz} Hz: expected about +1200 cents, got {error:+.1}"
        );
    }
    Ok(())
}
