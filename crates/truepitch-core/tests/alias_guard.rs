//! The alias guard must work on any note, not only below 100 Hz.
//!
//! Plain harmonic-product-spectrum seeding picks the octave above a weak
//! fundamental when the upper partials dominate. The guard in `dsp.rs` has no
//! frequency limit, so a weak-fundamental note above 100 Hz is rescued too.
//! This test pins that behaviour.

mod common;

use common::{add_noise, empty_partials, fill_stiff_string};
use truepitch_core::{AnalyzerConfig, DspAnalyzer};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// B3 on a guitar. The fundamental is a tenth of the strongest partial.
const F0_HZ: f64 = 246.94;
const STIFFNESS_B: f64 = 0.0003;
const WEAK_FUNDAMENTAL_AMPS: [f64; 8] = [0.03, 0.30, 0.25, 0.20, 0.15, 0.10, 0.08, 0.06];

#[test]
fn weak_fundamental_above_100_hz_is_not_read_an_octave_high() -> TestResult {
    let cfg = AnalyzerConfig {
        sample_rate_hz: 48_000.0,
        frame_size: 16384,
        min_freq_hz: 40.0,
        max_freq_hz: 1500.0,
        max_partials: 8,
        noise_floor_db: -65.0,
    };
    let mut analyzer = DspAnalyzer::new(cfg)?;
    let mut partials = empty_partials(cfg.max_partials);

    for noise in [0.01, 0.03] {
        let mut samples = vec![0.0_f64; cfg.frame_size];
        fill_stiff_string(
            &mut samples,
            cfg.sample_rate_hz,
            F0_HZ,
            STIFFNESS_B,
            &WEAK_FUNDAMENTAL_AMPS,
        )?;
        add_noise(&mut samples, noise, 0x1234_5678_9abc_def0)?;

        let (_, estimate) = analyzer.analyze_frame(&samples, &mut partials)?;
        let error_cents = 1200.0 * (estimate.f0_hz / F0_HZ).log2();
        assert!(
            error_cents.abs() < 5.0,
            "noise {noise}: expected {F0_HZ} Hz, got {} Hz ({error_cents:.1} cents)",
            estimate.f0_hz
        );
    }
    Ok(())
}
