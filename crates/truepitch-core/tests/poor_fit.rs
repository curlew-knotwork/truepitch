//! Noise must not read as a note (BACKLOG TP-11).
//!
//! Before the fit-quality check, about half of all noise-only frames gave a
//! confident reading: the stiffness fit will draw a line through any three
//! peaks, and noise has plenty of peaks. These tests pin the fix from outside,
//! through the same `analyze_frame` the app calls.
//!
//! The noise is uniform, from a fixed-seed generator, so a failure reproduces
//! exactly and the numbers below do not drift between runs. (The TP-11
//! measurements used Gaussian, pink and brown noise too; uniform is the one the
//! shared test helper already provides.)

mod common;

use common::{add_noise, empty_partials, fill_stiff_string};
use truepitch_core::{AnalyzerConfig, DspAnalyzer, TruePitchError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SAMPLE_RATE_HZ: f64 = 48_000.0;
const FRAME_SIZE: usize = 16_384;

fn config() -> AnalyzerConfig {
    AnalyzerConfig {
        sample_rate_hz: SAMPLE_RATE_HZ,
        frame_size: FRAME_SIZE,
        min_freq_hz: 28.0,
        max_freq_hz: 1500.0,
        max_partials: 8,
        noise_floor_db: -65.0,
    }
}

/// Uniform noise of the given peak amplitude, different for every frame.
fn noise_frame(amplitude: f64, seed: u64) -> Result<Vec<f64>, Box<dyn std::error::Error>> {
    let mut frame = vec![0.0_f64; FRAME_SIZE];
    add_noise(&mut frame, amplitude, seed)?;
    Ok(frame)
}

#[test]
fn noise_alone_almost_never_reads_as_a_note() -> TestResult {
    // 400 frames of noise, loud enough to clear the noise floor, at four levels.
    // Before the fit-quality check about half of them gave a reading.
    let mut analyzer = DspAnalyzer::new(config())?;
    let mut partials = empty_partials(8);

    let mut frames = 0_u32;
    let mut readings = 0_u32;
    for (level, amplitude) in [0.3, 0.1, 0.03, 0.01].into_iter().enumerate() {
        for i in 0..100_u64 {
            let seed = 0x9e37_79b9_7f4a_7c15_u64.wrapping_mul(i + 1 + 1000 * (level as u64 + 1));
            let frame = noise_frame(amplitude, seed)?;
            frames += 1;
            if analyzer.analyze_frame(&frame, &mut partials).is_ok() {
                readings += 1;
            }
        }
    }

    // The measured rate with the check is under 1%. Allow 3% so a different
    // random sequence does not make the test flaky, and still sit far below
    // the roughly 50% it replaces.
    assert!(
        readings * 100 <= frames * 3,
        "{readings} of {frames} noise frames gave a reading"
    );
    Ok(())
}

#[test]
fn a_rejected_noise_frame_says_poor_fit_not_something_misleading() -> TestResult {
    let mut analyzer = DspAnalyzer::new(config())?;
    let mut partials = empty_partials(8);

    // Find noise frames that get far enough to be fitted at all, and check the
    // reason they are refused is the fit quality.
    let mut poor_fits = 0_u32;
    for i in 0..200_u64 {
        let frame = noise_frame(0.1, 0x5eed_0000_0000_0001 ^ (i << 8))?;
        if let Err(TruePitchError::PoorFit { residual }) =
            analyzer.analyze_frame(&frame, &mut partials)
        {
            assert!(
                residual.is_finite() && residual > 0.0,
                "residual {residual}"
            );
            poor_fits += 1;
        }
    }
    assert!(
        poor_fits > 20,
        "only {poor_fits} of 200 noise frames were refused as a poor fit"
    );
    Ok(())
}

#[test]
fn a_real_string_with_light_noise_is_still_read() -> TestResult {
    // The check must not cost real notes. A clean low-E-like string with a
    // little noise on top, across 40 different noise sequences.
    let mut analyzer = DspAnalyzer::new(config())?;
    let mut partials = empty_partials(8);
    let amps = [0.5, 0.4, 0.3, 0.2, 0.15, 0.1, 0.08, 0.06];

    let mut read = 0_u32;
    for i in 0..40_u64 {
        let mut frame = vec![0.0_f64; FRAME_SIZE];
        fill_stiff_string(&mut frame, SAMPLE_RATE_HZ, 82.41, 3e-4, &amps)?;
        add_noise(&mut frame, 0.02, 0xabcd_ef01_2345_6789 ^ (i << 16))?;
        if let Ok((_, estimate)) = analyzer.analyze_frame(&frame, &mut partials) {
            assert!((estimate.f0_hz - 82.41).abs() < 0.5, "{estimate:?}");
            read += 1;
        }
    }
    assert_eq!(read, 40, "only {read} of 40 noisy strings were read");
    Ok(())
}
