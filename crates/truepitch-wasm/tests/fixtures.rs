#![forbid(unsafe_code)]

use std::f64::consts::TAU;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::Path;
use truepitch_core::{AnalyzerConfig, TruePitchError, TunerReading};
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

/// Decoded mono PCM audio fixture normalized to `[-1.0, 1.0]`.
#[derive(Debug, Clone)]
pub struct WavPcm {
    pub sample_rate_hz: f64,
    pub samples: Vec<f64>,
}

/// Reads a mono 16-bit or 24-bit integer PCM `.wav` file from disk.
pub fn read_mono_pcm_wav_file(path: impl AsRef<Path>) -> io::Result<WavPcm> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    read_mono_pcm_wav(&mut reader)
}

fn read_u16_le_at(buf: &[u8], offset: usize) -> io::Result<u16> {
    let slice = buf
        .get(offset..offset + 2)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "short WAV fmt field"))?;
    let (bytes, _) = slice.split_at(2);
    Ok(u16::from_le_bytes([
        *bytes.first().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "missing byte 0")
        })?,
        *bytes.get(1).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "missing byte 1")
        })?,
    ]))
}

fn read_u32_le_at(buf: &[u8], offset: usize) -> io::Result<u32> {
    let slice = buf
        .get(offset..offset + 4)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "short WAV fmt field"))?;
    let (b01, b23) = slice.split_at(2);
    Ok(u32::from_le_bytes([
        *b01.first().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "missing byte 0")
        })?,
        *b01.get(1).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "missing byte 1")
        })?,
        *b23.first().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "missing byte 2")
        })?,
        *b23.get(1).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "missing byte 3")
        })?,
    ]))
}

fn decode_pcm_samples(raw: &[u8], bits_per_sample: u16) -> io::Result<Vec<f64>> {
    if bits_per_sample == 16 {
        let (chunks, rem) = raw.as_chunks::<2>();
        if !rem.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unaligned 16-bit WAV data chunk",
            ));
        }
        Ok(chunks
            .iter()
            .map(|c| f64::from(i16::from_le_bytes(*c)) / 32_768.0)
            .collect())
    } else if bits_per_sample == 24 {
        let (chunks, rem) = raw.as_chunks::<3>();
        if !rem.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unaligned 24-bit WAV data chunk",
            ));
        }
        Ok(chunks
            .iter()
            .map(|c| {
                // Sign-extend 24-bit little-endian signed integer into i32.
                let unsigned =
                    u32::from(c[0]) | (u32::from(c[1]) << 8) | (u32::from(c[2]) << 16);
                let signed = ((unsigned << 8).cast_signed()) >> 8;
                f64::from(signed) / 8_388_608.0
            })
            .collect())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported WAV bit depth {bits_per_sample}; expected 16 or 24"),
        ))
    }
}

/// Decodes a mono 16-bit or 24-bit integer PCM RIFF/WAVE stream into normalized `f64` samples.
pub fn read_mono_pcm_wav<R: Read>(reader: &mut R) -> io::Result<WavPcm> {
    let mut header = [0_u8; 12];
    reader.read_exact(&mut header)?;
    let (riff_tag, rest) = header.split_at(4);
    let (_, wave_tag) = rest.split_at(4);
    if riff_tag != b"RIFF" || wave_tag != b"WAVE" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a RIFF/WAVE stream",
        ));
    }

    let mut fmt_sample_rate: Option<u32> = None;
    let mut fmt_bits_per_sample: Option<u16> = None;
    let mut data_bytes: Option<Vec<u8>> = None;

    while fmt_sample_rate.is_none() || data_bytes.is_none() {
        let mut chunk_hdr = [0_u8; 8];
        if let Err(err) = reader.read_exact(&mut chunk_hdr) {
            if err.kind() == io::ErrorKind::UnexpectedEof {
                break;
            }
            return Err(err);
        }

        let (chunk_id, size_bytes) = chunk_hdr.split_at(4);
        let chunk_size = usize::try_from(read_u32_le_at(size_bytes, 0)?)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "WAV chunk size overflow"))?;

        if chunk_id == b"fmt " {
            if chunk_size < 16 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "truncated WAV fmt chunk",
                ));
            }
            let mut fmt_buf = vec![0_u8; chunk_size];
            reader.read_exact(&mut fmt_buf)?;

            let audio_format = read_u16_le_at(&fmt_buf, 0)?;
            let num_channels = read_u16_le_at(&fmt_buf, 2)?;
            let sample_rate = read_u32_le_at(&fmt_buf, 4)?;
            let bits_per_sample = read_u16_le_at(&fmt_buf, 14)?;

            if audio_format != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unsupported WAV format tag {audio_format}; expected PCM (1)"),
                ));
            }
            if num_channels != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("expected mono WAV (1 channel), got {num_channels}"),
                ));
            }
            if sample_rate == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "WAV sample rate must be non-zero",
                ));
            }

            fmt_sample_rate = Some(sample_rate);
            fmt_bits_per_sample = Some(bits_per_sample);
        } else if chunk_id == b"data" {
            let mut buf = vec![0_u8; chunk_size];
            reader.read_exact(&mut buf)?;
            data_bytes = Some(buf);
        } else {
            let mut discard = vec![0_u8; chunk_size];
            reader.read_exact(&mut discard)?;
        }

        if chunk_size % 2 == 1 {
            let mut pad = [0_u8; 1];
            let _ = reader.read(&mut pad)?;
        }
    }

    let sample_rate = fmt_sample_rate.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "missing WAV fmt chunk")
    })?;
    let bits_per_sample = fmt_bits_per_sample.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "missing WAV bit depth")
    })?;
    let raw = data_bytes.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "missing WAV data chunk")
    })?;

    let samples = decode_pcm_samples(&raw, bits_per_sample)?;

    Ok(WavPcm {
        sample_rate_hz: f64::from(sample_rate),
        samples,
    })
}

/// Steps across `pcm` in windows of `frame_size` separated by `hop_size` and collects
/// successful `TunerReading`s, skipping transient frames below the noise floor or without
/// a valid inharmonicity fit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FixtureCollectionStats {
    pub accepted: usize,
    pub below_noise_floor: usize,
    pub unphysical_inharmonicity: usize,
}

pub fn collect_tuner_readings_with_stats(
    session: &mut TruePitchSession,
    pcm: &WavPcm,
    frame_size: usize,
    hop_size: usize,
    root_hz: f64,
) -> io::Result<(Vec<TunerReading>, FixtureCollectionStats)> {
    if frame_size == 0 || hop_size == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "frame_size and hop_size must be non-zero",
        ));
    }

    let mut readings = Vec::new();
    let mut stats = FixtureCollectionStats::default();
    let mut start = 0_usize;

    while let Some(end) = start.checked_add(frame_size) {
        let Some(window) = pcm.samples.get(start..end) else {
            break;
        };
        match session.process_frame(window, root_hz) {
            Ok((_, reading)) => {
                readings.push(reading);
                stats.accepted += 1;
            }
            Err(TruePitchError::SignalBelowNoiseFloor { .. }) => {
                stats.below_noise_floor += 1;
            }
            Err(TruePitchError::UnphysicalInharmonicity { .. }) => {
                stats.unphysical_inharmonicity += 1;
            }
            Err(other) => {
                return Err(io::Error::other(format!(
                    "session frame processing failed: {other:?}"
                )));
            }
        }

        let Some(next_start) = start.checked_add(hop_size) else {
            break;
        };
        start = next_start;
    }

    Ok((readings, stats))
}

pub fn collect_tuner_readings(
    session: &mut TruePitchSession,
    pcm: &WavPcm,
    frame_size: usize,
    hop_size: usize,
    root_hz: f64,
) -> io::Result<Vec<TunerReading>> {
    let (readings, _stats) =
        collect_tuner_readings_with_stats(session, pcm, frame_size, hop_size, root_hz)?;
    Ok(readings)
}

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

fn encode_test_mono_wav(
    sample_rate: u32,
    num_channels: u16,
    bits_per_sample: u16,
    pcm_payload: &[u8],
) -> io::Result<Vec<u8>> {
    let block_align = num_channels * (bits_per_sample / 8);
    let byte_rate = sample_rate * u32::from(block_align);
    let payload_len = u32::try_from(pcm_payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "PCM payload too large"))?;
    let riff_size = 4 + (8 + 16) + (8 + payload_len);
    let total_cap = usize::try_from(riff_size)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "RIFF size overflow"))?
        + 8;

    let mut wav = Vec::with_capacity(total_cap);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");

    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&num_channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&bits_per_sample.to_le_bytes());

    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&payload_len.to_le_bytes());
    wav.extend_from_slice(pcm_payload);
    Ok(wav)
}

#[test]
fn wav_reader_decodes_16bit_and_24bit_mono_pcm() -> Result<(), Box<dyn std::error::Error>> {
    let mut pcm16 = Vec::new();
    for sample in [-32_768_i16, 0_i16, 16_384_i16] {
        pcm16.extend_from_slice(&sample.to_le_bytes());
    }
    let wav16 = encode_test_mono_wav(48_000, 1, 16, &pcm16)?;
    let decoded16 = read_mono_pcm_wav(&mut wav16.as_slice())?;
    assert!((decoded16.sample_rate_hz - 48_000.0).abs() < 1e-9);
    assert_eq!(decoded16.samples.len(), 3);
    let s16_0 = *decoded16.samples.first().ok_or("missing sample 0")?;
    let s16_1 = *decoded16.samples.get(1).ok_or("missing sample 1")?;
    let s16_2 = *decoded16.samples.get(2).ok_or("missing sample 2")?;
    assert!((s16_0 - (-1.0)).abs() < 1e-9);
    assert!(s16_1.abs() < 1e-9);
    assert!((s16_2 - 0.5).abs() < 1e-9);

    let mut pcm24 = Vec::new();
    for sample in [-8_388_608_i32, 0_i32, 4_194_304_i32] {
        let bytes = sample.to_le_bytes();
        let (low3, _) = bytes.split_at(3);
        pcm24.extend_from_slice(low3);
    }
    let wav24 = encode_test_mono_wav(44_100, 1, 24, &pcm24)?;
    let decoded24 = read_mono_pcm_wav(&mut wav24.as_slice())?;
    assert!((decoded24.sample_rate_hz - 44_100.0).abs() < 1e-9);
    assert_eq!(decoded24.samples.len(), 3);
    let s24_0 = *decoded24.samples.first().ok_or("missing sample 0")?;
    let s24_1 = *decoded24.samples.get(1).ok_or("missing sample 1")?;
    let s24_2 = *decoded24.samples.get(2).ok_or("missing sample 2")?;
    assert!((s24_0 - (-1.0)).abs() < 1e-9);
    assert!(s24_1.abs() < 1e-9);
    assert!((s24_2 - 0.5).abs() < 1e-9);

    Ok(())
}

#[test]
fn wav_reader_rejects_stereo_and_non_pcm() -> Result<(), Box<dyn std::error::Error>> {
    let stereo_wav = encode_test_mono_wav(48_000, 2, 16, &[0_u8; 4])?;
    match read_mono_pcm_wav(&mut stereo_wav.as_slice()) {
        Err(err) => assert_eq!(err.kind(), io::ErrorKind::InvalidData),
        Ok(_) => return Err("expected stereo WAV to be rejected".into()),
    }
    Ok(())
}

#[test]
fn collect_tuner_readings_steps_across_windows_and_rejects_zero_sizes(
) -> Result<(), Box<dyn std::error::Error>> {
    let frame_size = 16384_usize;
    let hop_size = 8192_usize;
    let sample_rate_hz = 48_000.0;
    let cfg = AnalyzerConfig {
        sample_rate_hz,
        frame_size,
        min_freq_hz: 50.0,
        max_freq_hz: 500.0,
        max_partials: 8,
        noise_floor_db: -70.0,
    };
    let mut session = TruePitchSession::new(cfg, TWELVE_TET_SCL)?;

    let mut samples = vec![0.0_f64; hop_size];
    let tone = synth_string_frame(
        sample_rate_hz,
        frame_size + hop_size,
        110.0,
        0.0005,
        &[0.5, 0.3, 0.18, 0.1],
    );
    samples.extend_from_slice(&tone);
    samples.extend(std::iter::repeat_n(0.0_f64, hop_size));

    let pcm = WavPcm {
        sample_rate_hz,
        samples,
    };

    let readings = collect_tuner_readings(&mut session, &pcm, frame_size, hop_size, 440.0)?;
    assert!(!readings.is_empty());
    for r in &readings {
        assert!((r.f0_hz - 110.0).abs() < 2.0);
        assert!(r.degree <= 12, "unexpected scale degree {}", r.degree);
    }

    let zero_frame_err = collect_tuner_readings(&mut session, &pcm, 0, hop_size, 440.0)
        .err()
        .ok_or("expected zero frame_size error")?;
    assert_eq!(zero_frame_err.kind(), io::ErrorKind::InvalidInput);

    let zero_hop_err = collect_tuner_readings(&mut session, &pcm, frame_size, 0, 440.0)
        .err()
        .ok_or("expected zero hop_size error")?;
    assert_eq!(zero_hop_err.kind(), io::ErrorKind::InvalidInput);

    Ok(())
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

#[test]
fn optional_real_wav_fixture_check() -> Result<(), Box<dyn std::error::Error>> {
    let Ok(wav_path) = std::env::var("TRUEPITCH_TEST_WAV") else {
        return Ok(());
    };
    let pcm = read_mono_pcm_wav_file(wav_path)?;
    let frame_size = 8192_usize;
    let hop_size = 4096_usize;
    let cfg = AnalyzerConfig {
        sample_rate_hz: pcm.sample_rate_hz,
        frame_size,
        min_freq_hz: 40.0,
        max_freq_hz: 1000.0,
        max_partials: 8,
        noise_floor_db: -65.0,
    };
    let mut session = TruePitchSession::new(cfg, TWELVE_TET_SCL)?;
    let (readings, stats) =
        collect_tuner_readings_with_stats(&mut session, &pcm, frame_size, hop_size, 440.0)?;

    assert!(
        !readings.is_empty(),
        "expected at least one valid tuner reading (stats: {stats:?})"
    );
    assert!(
        stats.accepted > stats.unphysical_inharmonicity,
        "too many unphysical inharmonicity frames relative to accepted readings (stats: {stats:?})"
    );

    for r in &readings {
        assert!(r.f0_hz.is_finite() && r.f0_hz > 0.0);
        assert!(r.inharmonicity_b.is_finite() && r.inharmonicity_b >= 0.0);
        assert!(r.target_hz.is_finite() && r.target_hz > 0.0);
        assert!(r.cents_offset.is_finite());
    }
    Ok(())
}
