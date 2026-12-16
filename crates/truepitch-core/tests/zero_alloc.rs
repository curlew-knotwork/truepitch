//! Zero-allocation checks for the per-frame analysis path (TP-09).
//!
//! This is an integration test so the counting allocator, which needs `unsafe`,
//! stays outside `truepitch-core`, which is `#![forbid(unsafe_code)]`.
//!
//! Counters are thread-local: the test harness runs tests on parallel threads,
//! and a process-wide counter would charge one test for another's allocations.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

mod common;

use common::{empty_partials, fill_stiff_string};
use truepitch_core::{AnalyzerConfig, DspAnalyzer, ScalaScale, TruePitchError};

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

    let (results, events) = count_events(|| -> Result<(), TruePitchError> {
        for _ in 0..8 {
            analyzer.analyze_frame(&samples, &mut partials)?;
        }
        Ok(())
    });
    results?;
    assert_eq!(events, 0, "8 frames touched the heap {events} time(s)");
    Ok(())
}

const TWELVE_TET: &str =
    "12-TET\n12\n100.0\n200.0\n300.0\n400.0\n500.0\n600.0\n700.0\n800.0\n900.0\n1000.0\n1100.0\n1200.0\n";

#[test]
fn scale_evaluate_does_not_allocate() -> TestResult {
    let scale = ScalaScale::parse(TWELVE_TET)?;

    let (results, events) = count_events(|| -> Result<(), TruePitchError> {
        // Several octaves, and a few cents either side of an octave line.
        for hz in [27.5, 87.31, 439.0, 440.0, 441.0, 879.0, 880.0, 1760.0] {
            scale.evaluate(hz, 440.0)?;
        }
        Ok(())
    });
    results?;
    assert_eq!(events, 0, "evaluate touched the heap {events} time(s)");

    // The error path is part of the hot path too: a bad root is reported with
    // a static message, not a formatted one.
    let (bad, events) = count_events(|| scale.evaluate(440.0, -1.0));
    assert!(matches!(bad, Err(TruePitchError::InvalidArgument(_))));
    assert_eq!(
        events, 0,
        "evaluate's error path touched the heap {events} time(s)"
    );
    Ok(())
}

#[test]
fn analyze_and_tune_does_not_allocate() -> TestResult {
    let cfg = low_string_config();
    let mut analyzer = DspAnalyzer::new(cfg)?;
    let scale = ScalaScale::parse(TWELVE_TET)?;
    let mut samples = vec![0.0_f64; cfg.frame_size];
    fill_stiff_string(
        &mut samples,
        cfg.sample_rate_hz,
        87.31,
        0.0003,
        &GUITAR_F2_AMPS,
    )?;
    let mut partials = empty_partials(cfg.max_partials);

    let (result, events) =
        count_events(|| analyzer.analyze_and_tune(&samples, &mut partials, &scale, 440.0));
    let (_analysis, reading) = result?;

    assert_eq!(
        events, 0,
        "analyze_and_tune touched the heap {events} time(s)"
    );
    // F2 is 28 semitones below A4, so it is degree 8 of the 12 (-28 mod 12),
    // and its target is F2 itself, 87.307 Hz.
    assert_eq!(reading.degree, 8, "{reading:?}");
    assert!((reading.target_hz - 87.307).abs() < 0.01, "{reading:?}");
    assert!(reading.cents_offset.abs() < 5.0, "{reading:?}");
    Ok(())
}
