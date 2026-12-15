## Sample Fixtures & Test Helpers
- **Spec vs. Fixtures:** Keep `SPEC.md` limited to normative requirements; document external sample sets and offline test helpers in `README.md` or `TESTING.md`.
- **External Libraries:** Open-license repositories such as `VSCO-2-CE` (GitHub), `FreePats`, `SFZ Instruments`, `Freesound`, and `Musical Artifacts` provide single-note string and piano recordings for manual/offline stress testing.
- **Test Isolation:** Keep PCM/WAV decoding in test-only helpers (`tests/` or `examples/`) rather than adding audio file decoders to `truepitch-core` or `truepitch-wasm`.
