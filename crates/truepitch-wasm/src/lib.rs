#![forbid(unsafe_code)]

use truepitch_core::{
    evaluate_tuner, AnalyzerConfig, DspAnalyzer, FrameAnalysis, InharmonicityEstimate,
    PartialPeak, ScalaScale, TruePitchError, TunerReading,
};

/// Stateful host/Wasm tuner session with pre-allocated partial scratch storage.
pub struct TruePitchSession {
    analyzer: DspAnalyzer,
    partials_buf: Vec<PartialPeak>,
    scale: ScalaScale,
}

impl TruePitchSession {
    /// Creates a new tuner session from an `AnalyzerConfig` and Scala `.scl` definition.
    pub fn new(config: AnalyzerConfig, scl_source: &str) -> Result<Self, TruePitchError> {
        let scale = ScalaScale::parse(scl_source)?;
        let analyzer = DspAnalyzer::new(config)?;
        let partials_buf = vec![
            PartialPeak {
                harmonic_number: 0,
                frequency_hz: 0.0,
                amplitude: 0.0,
            };
            config.max_partials
        ];
        Ok(Self {
            analyzer,
            partials_buf,
            scale,
        })
    }

    /// Replaces the active Scala scale for subsequent frame evaluations.
    pub fn set_scale(&mut self, scl_source: &str) -> Result<(), TruePitchError> {
        self.scale = ScalaScale::parse(scl_source)?;
        Ok(())
    }

    /// Returns a reference to the currently loaded Scala scale.
    pub fn scale(&self) -> &ScalaScale {
        &self.scale
    }

    /// Evaluates a pre-computed `InharmonicityEstimate` against the active scale.
    pub fn evaluate_estimate(
        &self,
        estimate: InharmonicityEstimate,
        root_hz: f64,
    ) -> Result<TunerReading, TruePitchError> {
        evaluate_tuner(estimate, &self.scale, root_hz)
    }

    /// Analyzes a PCM frame and evaluates pitch against the active scale with zero per-frame allocations.
    pub fn process_frame(
        &mut self,
        samples: &[f64],
        root_hz: f64,
    ) -> Result<(FrameAnalysis, TunerReading), TruePitchError> {
        self.analyzer
            .analyze_and_tune(samples, &mut self.partials_buf, &self.scale, root_hz)
    }
}

pub fn check_core_error() -> Result<(), TruePitchError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const SAMPLE_12_TET: &str = "\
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

    #[test]
    fn session_processes_harmonic_frame_and_matches_scale() -> Result<(), Box<dyn std::error::Error>>
    {
        let cfg = AnalyzerConfig {
            sample_rate_hz: 48000.0,
            frame_size: 16384,
            min_freq_hz: 50.0,
            max_freq_hz: 500.0,
            max_partials: 8,
            noise_floor_db: -60.0,
        };
        let mut session = TruePitchSession::new(cfg, SAMPLE_12_TET)?;
        assert_eq!(session.scale().num_notes(), 12);

        let f0 = 110.0_f64;
        let b = 0.0008_f64;
        let mut samples = vec![0.0_f64; cfg.frame_size];
        for (i, sample) in samples.iter_mut().enumerate() {
            let t = i as f64 / cfg.sample_rate_hz;
            let mut val = 0.0_f64;
            let amps = [0.35_f64, 0.25, 0.18, 0.12, 0.08];
            for (idx, &amp) in amps.iter().enumerate() {
                let h = (idx + 1) as f64;
                let fh = f0 * h * (1.0 + b * h * h).sqrt();
                val += amp * (TAU * fh * t).sin();
            }
            *sample = val;
        }

        let (frame, reading) = session.process_frame(&samples, 440.0)?;
        assert!(frame.partial_count >= 3);
        assert!((reading.f0_hz - f0).abs() < 1.0);
        assert!(reading.inharmonicity_b > 0.0);
        assert_eq!(reading.degree, 0);
        assert!((reading.target_hz - 110.0).abs() < 1e-6);
        assert!(reading.cents_offset.abs() < 20.0);
        Ok(())
    }

    #[test]
    fn evaluate_tuner_rejects_non_finite_and_non_positive_inputs() -> Result<(), Box<dyn std::error::Error>> {
        let scale = ScalaScale::parse(SAMPLE_12_TET)?;

        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let err_f0 = evaluate_tuner(
                InharmonicityEstimate {
                    f0_hz: bad,
                    inharmonicity_b: 0.0001,
                    partials_used: 4,
                },
                &scale,
                440.0,
            );
            assert!(matches!(err_f0, Err(TruePitchError::NonFiniteInput)));

            let err_b = evaluate_tuner(
                InharmonicityEstimate {
                    f0_hz: 440.0,
                    inharmonicity_b: bad,
                    partials_used: 4,
                },
                &scale,
                440.0,
            );
            assert!(matches!(err_b, Err(TruePitchError::NonFiniteInput)));

            let err_root = evaluate_tuner(
                InharmonicityEstimate {
                    f0_hz: 440.0,
                    inharmonicity_b: 0.0001,
                    partials_used: 4,
                },
                &scale,
                bad,
            );
            assert!(matches!(err_root, Err(TruePitchError::NonFiniteInput)));
        }

        for non_pos in [0.0, -220.0] {
            let err_f0 = evaluate_tuner(
                InharmonicityEstimate {
                    f0_hz: non_pos,
                    inharmonicity_b: 0.0001,
                    partials_used: 4,
                },
                &scale,
                440.0,
            );
            assert!(matches!(err_f0, Err(TruePitchError::InvalidConfig(_))));

            let err_root = evaluate_tuner(
                InharmonicityEstimate {
                    f0_hz: 440.0,
                    inharmonicity_b: 0.0001,
                    partials_used: 4,
                },
                &scale,
                non_pos,
            );
            assert!(matches!(err_root, Err(TruePitchError::InvalidConfig(_))));
        }

        Ok(())
    }

    #[test]
    fn non_octave_period_and_sub_root_octave_wrap() -> Result<(), Box<dyn std::error::Error>> {
        let scl = "\
! Non-octave 3/2 period scale
Bohlen-style test
3
200.0
400.0
3/2
";
        let scale = ScalaScale::parse(scl)?;
        let target = 440.0_f64 * 2.0_f64.powf(200.0 / 1200.0);
        let est = InharmonicityEstimate {
            f0_hz: target,
            inharmonicity_b: 0.0002,
            partials_used: 5,
        };
        let reading = evaluate_tuner(est, &scale, 440.0)?;
        assert_eq!(reading.degree, 1);
        assert!((reading.target_hz - target).abs() < 1e-6);
        assert!(reading.cents_offset.abs() < 1e-6);
        Ok(())
    }

    #[test]
    fn failed_set_scale_preserves_existing_scale_and_rejects_bad_frame() -> Result<(), Box<dyn std::error::Error>> {
        let cfg = AnalyzerConfig {
            sample_rate_hz: 48000.0,
            frame_size: 1024,
            min_freq_hz: 50.0,
            max_freq_hz: 500.0,
            max_partials: 4,
            noise_floor_db: -60.0,
        };
        let mut session = TruePitchSession::new(cfg, SAMPLE_12_TET)?;
        let before_notes = session.scale().num_notes();

        let bad_scale = session.set_scale("broken
not_a_number
");
        assert!(matches!(bad_scale, Err(TruePitchError::ScalaParseError(_))));
        assert_eq!(session.scale().num_notes(), before_notes);

        let wrong_len = vec![0.0_f64; 512];
        let err = session.process_frame(&wrong_len, 440.0);
        assert!(matches!(
            err,
            Err(TruePitchError::FrameLengthMismatch {
                expected: 1024,
                actual: 512
            })
        ));
        Ok(())
    }

    #[test]
    fn session_rejects_invalid_scala_source() {
        let cfg = AnalyzerConfig {
            sample_rate_hz: 48000.0,
            frame_size: 2048,
            min_freq_hz: 50.0,
            max_freq_hz: 500.0,
            max_partials: 4,
            noise_floor_db: -60.0,
        };
        let err = TruePitchSession::new(cfg, "invalid scale\n0\n");
        assert!(matches!(err, Err(TruePitchError::ScalaParseError(_))));
    }
}
