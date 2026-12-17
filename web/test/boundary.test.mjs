// Drives the real compiled wasm through the same calls the worklet makes.
// Needs `make web-pkg` first. Run with `node --test web/test`.

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";

import { FrameOutcome, WasmPitchSession, initSync } from "../pkg/truepitch_wasm.js";

const SAMPLE_RATE_HZ = 48000;
const FRAME_SIZE = 16384;
const ROOT_HZ = 440;
const TWELVE_TET = `12-TET
12
${Array.from({ length: 12 }, (_, i) => `${(i + 1) * 100}.0`).join("\n")}
`;

initSync({ module: await readFile(new URL("../pkg/truepitch_wasm_bg.wasm", import.meta.url)) });

function newSession() {
  return new WasmPitchSession(SAMPLE_RATE_HZ, FRAME_SIZE, 28, 1500, 8, -65, TWELVE_TET);
}

/** A stiff string: partial n sits at n * f0 * sqrt(1 + B * n^2). */
function stiffString(f0Hz, b, partials = 8) {
  const frame = new Float64Array(FRAME_SIZE);
  for (let n = 1; n <= partials; n++) {
    const hz = n * f0Hz * Math.sqrt(1 + b * n * n);
    for (let i = 0; i < FRAME_SIZE; i++) {
      frame[i] += (0.5 / n) * Math.sin((2 * Math.PI * hz * i) / SAMPLE_RATE_HZ);
    }
  }
  return frame;
}

test("a clear note is a Reading, with the pitch in the getters", () => {
  const session = newSession();
  assert.equal(session.process_frame(stiffString(110, 0.0005), ROOT_HZ), FrameOutcome.Reading);
  assert.ok(Math.abs(session.f0_hz - 110) < 0.5, `f0 ${session.f0_hz}`);
  assert.ok(Math.abs(session.cents_offset) < 5, `cents ${session.cents_offset}`);
  assert.ok(session.degree < 12);
  assert.ok(session.partials_used >= 3);
  session.free();
});

test("a 5-string bass low B (30.87 Hz) is read at its own pitch, not an octave up", () => {
  // The app's lower limit is 28 Hz. With the old limit of 40 Hz this note read 61.7 Hz.
  const session = newSession();
  assert.equal(session.process_frame(stiffString(30.868, 0.0004), ROOT_HZ), FrameOutcome.Reading);
  assert.ok(Math.abs(session.f0_hz - 30.868) < 0.3, `f0 ${session.f0_hz}`);
  session.free();
});

test("silence is Quiet, not an error", () => {
  const session = newSession();
  assert.equal(session.process_frame(new Float64Array(FRAME_SIZE), ROOT_HZ), FrameOutcome.Quiet);
  session.free();
});

test("a pure tone has no harmonics to fit, so it is Unstable, not an error", () => {
  const session = newSession();
  assert.equal(session.process_frame(stiffString(220, 0, 1), ROOT_HZ), FrameOutcome.Unstable);
  session.free();
});

test("a real fault throws a readable message", () => {
  const session = newSession();
  assert.throws(
    () => session.process_frame(new Float64Array(128), ROOT_HZ),
    (err) => /frame/i.test(String(err)) && !/FrameLengthMismatch \{/.test(String(err)),
  );
  assert.throws(
    () => session.process_frame(stiffString(110, 0.0005), -1),
    (err) => /root_hz/.test(String(err)),
  );
  session.free();
});

test("a bad scale is rejected when the session is built", () => {
  assert.throws(
    () => new WasmPitchSession(SAMPLE_RATE_HZ, FRAME_SIZE, 28, 1500, 8, -65, "not a scale"),
    (err) => /scala|scale|\.scl/i.test(String(err)),
  );
});
