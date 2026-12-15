#![forbid(unsafe_code)]

use std::f64::consts::TAU;
use truepitch_core::AnalyzerConfig;
use truepitch_wasm::TruePitchSession;

const TWELVE_TET_SCL: &str = "\
! 12-TET reference scale
12 TET
12
100.0
200.0
300.0
400.0
500.0
600.0
700.0
800.0
900.0
1000.0
1100.0
2/1
";

/// Generates a synthetic plucked-string-like PCM frame with decay and inharmonicity B
/// for repeatable offline fixture tests without external binary assets.
pub fn synth_string_frame(
    sample_rate_hz: f64,
    frame_size: usize,
    f0_hz: f64,
    inharmonicity_b: f64,
    harmonic_amps: &[f64],
) -> Vec<f64> {
    let mut out = vec![0.0_f64; frame_size];
    for (i, sample) in out.iter_mut().enumerate() {
        let t = i as f64 / sample_rate_hz;
        let env = (-1.5_f64 * t).exp();
        let mut val = 0.0_f64;
        for (idx, &amp) in harmonic_amps.iter().enumerate() {
            let h = (idx + 1) as f64;
            let fh = f0_hz * h * (1.0 + inharmonicity_b * h * h).sqrt();
            val += amp * env * (TAU * fh * t).sin();
        }
        *sample = val;
    }
    out
}

#[test]
fn fixture_helper_runs_session_on_decayed_string_frame() -> Result<(), Box<dyn std::error::Error>> {
    let cfg = AnalyzerConfig {
        sample_rate_hz: 48000.0,
        frame_size: 16384,
        min_freq_hz: 50.0,
        max_freq_hz: 500.0,
        max_partials: 8,
        noise_floor_db: -70.0,
    };
    let mut session = TruePitchSession::new(cfg, TWELVE_TET_SCL)?;
    let frame = synth_string_frame(
        cfg.sample_rate_hz,
        cfg.frame_size,
        110.0,
        0.0008,
        &[0.45, 0.30, 0.20, 0.12, 0.08],
    );

    let (analysis, reading) = session.process_frame(&frame, 440.0)?;
    assert!(analysis.partial_count >= 3);
    assert!((reading.f0_hz - 110.0).abs() < 1.5);
    assert!(reading.inharmonicity_b >= 0.0);
    assert_eq!(reading.degree, 0);
    Ok(())
}
