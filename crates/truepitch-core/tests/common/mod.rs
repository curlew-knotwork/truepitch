//! Synthetic-signal helpers shared by the integration tests.

// Every test file compiles its own copy of this module and uses only some of
// the helpers, so the rest would be reported as dead code.
#![allow(dead_code)]

use std::f64::consts::PI;

use truepitch_core::PartialPeak;

/// Fills `out` with a stiff string: partial `n` sits at `n * f0 * sqrt(1 + b * n^2)`
/// and has amplitude `amps[n - 1]`.
///
/// Fails only if the frame is too long to index with a `u32`.
pub fn fill_stiff_string(
    out: &mut [f64],
    sample_rate_hz: f64,
    f0_hz: f64,
    b: f64,
    amps: &[f64],
) -> Result<(), Box<dyn std::error::Error>> {
    for (n, sample) in out.iter_mut().enumerate() {
        let t = f64::from(u32::try_from(n)?) / sample_rate_hz;
        let mut acc = 0.0_f64;
        for (idx, &amp) in amps.iter().enumerate() {
            let h = f64::from(u32::try_from(idx.saturating_add(1))?);
            let fh = f0_hz * h * (1.0 + b * h * h).sqrt();
            acc += amp * (2.0 * PI * fh * t).sin();
        }
        *sample = acc;
    }
    Ok(())
}

/// Adds deterministic uniform noise in `[-amplitude, amplitude]` to `samples`.
///
/// A fixed-seed linear congruential generator keeps the signal identical on
/// every run, so a failure can be reproduced exactly.
pub fn add_noise(
    samples: &mut [f64],
    amplitude: f64,
    seed: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    const BITS: u32 = 21;
    let scale = f64::from(1_u32 << BITS);
    let mut state = seed;
    for sample in samples.iter_mut() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        // Top bits of an LCG are the best distributed.
        let top = u32::try_from(state >> (64 - BITS))?;
        let unit = f64::from(top) / scale * 2.0 - 1.0;
        *sample += amplitude * unit;
    }
    Ok(())
}

/// A zeroed output slice for `analyze_frame`.
pub fn empty_partials(len: usize) -> Vec<PartialPeak> {
    vec![
        PartialPeak {
            harmonic_number: 0,
            frequency_hz: 0.0,
            amplitude: 0.0,
        };
        len
    ]
}
