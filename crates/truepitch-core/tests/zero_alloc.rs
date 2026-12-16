//! Zero-allocation checks for the per-frame analysis path (TP-09).
//!
//! This is an integration test so the counting allocator, which needs `unsafe`,
//! stays outside `truepitch-core`, which is `#![forbid(unsafe_code)]`.
//!
//! Counters are thread-local: the test harness runs tests on parallel threads,
//! and a process-wide counter would charge one test for another's allocations.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::PI;

use truepitch_core::{AnalyzerConfig, DspAnalyzer, PartialPeak};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct CountingAlloc;

thread_local! {
    // `const` init and no destructor: touching this never allocates.
    static EVENTS: Cell<usize> = const { Cell::new(0) };
}

fn bump() {
    // `try_with` so a late allocation during thread teardown cannot panic.
    let _ = EVENTS.try_with(|events| events.set(events.get().saturating_add(1)));
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        System.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        System.alloc_zeroed(layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        System.realloc(ptr, layout, new_size)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        bump();
        System.dealloc(ptr, layout);
    }
}

#[global_allocator]
static ALLOCATOR: CountingAlloc = CountingAlloc;

/// Runs `f` and returns its result with the number of alloc, realloc, and
/// dealloc calls made on this thread while it ran.
fn count_events<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = EVENTS.with(Cell::get);
    let out = f();
    let after = EVENTS.with(Cell::get);
    (out, after.saturating_sub(before))
}

/// Stiff-string signal `f_n = n * f0 * sqrt(1 + B n^2)`; `amps[n - 1]` is the
/// amplitude of partial `n`.
fn fill_stiff_string(
    out: &mut [f64],
    sample_rate_hz: f64,
    f0_hz: f64,
    b: f64,
    amps: &[f64],
) -> TestResult {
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

fn low_string_config() -> AnalyzerConfig {
    AnalyzerConfig {
        sample_rate_hz: 48000.0,
        frame_size: 16384,
        min_freq_hz: 40.0,
        max_freq_hz: 1500.0,
        max_partials: 8,
        noise_floor_db: -65.0,
    }
}

fn empty_partials(len: usize) -> Vec<PartialPeak> {
    vec![
        PartialPeak {
            harmonic_number: 0,
            frequency_hz: 0.0,
            amplitude: 0.0,
        };
        len
    ]
}

/// Analyses one weak-fundamental frame and asserts that `f0` is recovered and
/// that the call itself touched the heap zero times.
fn assert_recovers_without_allocating(
    f0_hz: f64,
    b: f64,
    amps: &[f64],
    tolerance_hz: f64,
) -> TestResult {
    let cfg = low_string_config();
    let mut analyzer = DspAnalyzer::new(cfg)?;
    let mut samples = vec![0.0_f64; cfg.frame_size];
    fill_stiff_string(&mut samples, cfg.sample_rate_hz, f0_hz, b, amps)?;
    let mut partials = empty_partials(cfg.max_partials);

    let (result, events) = count_events(|| analyzer.analyze_frame(&samples, &mut partials));
    let (_analysis, estimate) = result?;

    assert_eq!(events, 0, "analyze_frame touched the heap {events} time(s)");
    assert!(
        (estimate.f0_hz - f0_hz).abs() < tolerance_hz,
        "expected {f0_hz} Hz within {tolerance_hz} Hz, got {} Hz",
        estimate.f0_hz
    );
    Ok(())
}

#[test]
fn counter_observes_allocations() {
    let ((), events) = count_events(|| {
        let v = std::hint::black_box(vec![0_u8; 64]);
        drop(v);
    });
    assert!(events >= 2, "expected alloc + dealloc, saw {events}");
}

// Partial amplitudes (index 0 is the fundamental). These are the same
// weak-fundamental series the unit tests in `dsp.rs` use. The long tail of
// strong upper partials is what makes plain HPS lock onto an alias, so a
// shorter series would pass even without alias disambiguation.
const GUITAR_F2_AMPS: [f64; 12] = [
    0.005, 0.28, 0.24, 0.20, 0.16, 0.14, 0.12, 0.10, 0.08, 0.06, 0.05, 0.04,
];
const BASS_F1_AMPS: [f64; 10] = [0.002, 0.03, 0.22, 0.25, 0.20, 0.16, 0.12, 0.09, 0.07, 0.05];

// Frame is 16384 samples at 48 kHz, so one bin is 48000 / 16384 ~= 2.93 Hz.
// Parabolic interpolation on the Hann main lobe resolves well below a bin; the
// tolerance below is a quarter of a bin.
const TOLERANCE_HZ: f64 = 0.75;

#[test]
fn weak_fundamental_guitar_f2_is_recovered_without_allocating() -> TestResult {
    assert_recovers_without_allocating(87.31, 0.0003, &GUITAR_F2_AMPS, TOLERANCE_HZ)
}

#[test]
fn weak_fundamental_bass_f1_is_recovered_without_allocating() -> TestResult {
    assert_recovers_without_allocating(43.65, 0.0002, &BASS_F1_AMPS, TOLERANCE_HZ)
}

#[test]
fn repeated_frames_stay_allocation_free() -> TestResult {
    let cfg = low_string_config();
    let mut analyzer = DspAnalyzer::new(cfg)?;
    let mut samples = vec![0.0_f64; cfg.frame_size];
    fill_stiff_string(
        &mut samples,
        cfg.sample_rate_hz,
        87.31,
        0.0003,
        &GUITAR_F2_AMPS,
    )?;
    let mut partials = empty_partials(cfg.max_partials);

    let (results, events) = count_events(|| -> Result<(), truepitch_core::TruePitchError> {
        for _ in 0..8 {
            analyzer.analyze_frame(&samples, &mut partials)?;
        }
        Ok(())
    });
    results?;
    assert_eq!(events, 0, "8 frames touched the heap {events} time(s)");
    Ok(())
}
