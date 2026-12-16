// Must stay the first import so TextEncoder/TextDecoder exist in
// AudioWorkletGlobalScope before pkg/truepitch_wasm.js evaluates.
import "./worklet-polyfills.js";
import init, { WasmPitchSession } from "./pkg/truepitch_wasm.js";

const NO_READING_ERRORS = ["InsufficientPartials", "UnphysicalInharmonicity"];
const IDLE_HOP_THRESHOLD = 4;

function errorText(err) {
  return err instanceof Error ? err.message : String(err);
}

class TruePitchWorkletProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();

    const cfg = options?.processorOptions ?? {};
    this.frameSize = cfg.frameSize ?? 8192;
    this.hopSize = cfg.hopSize ?? 2048;
    this.rootHz = cfg.rootHz ?? 440.0;
    this.sampleRateHz = sampleRate;

    if (this.hopSize <= 0 || this.frameSize <= 0) {
      throw new RangeError("frameSize and hopSize must be positive integers");
    }

    this.ring = new Float64Array(this.frameSize * 2);
    this.windowScratch = new Float64Array(this.frameSize);
    this.writePos = 0;
    this.samplesSinceHop = 0;
    this.session = null;
    this.ready = false;
    this.quietHops = 0;
    this.unstableHops = 0;
    this.idleState = null;

    this.port.onmessage = async (event) => {
      const msg = event.data;
      if (!msg || typeof msg.type !== "string") {
        return;
      }

      if (msg.type === "init") {
        try {
          if (!this.ready) {
            await init({ module_or_path: msg.module });
          }
          this._buildSession(msg);
          this.ready = true;
          this.port.postMessage({
            type: "ready",
            sampleRateHz: this.sampleRateHz,
            frameSize: this.frameSize,
          });
        } catch (err) {
          this.port.postMessage({ type: "error", message: errorText(err) });
        }
      } else if (msg.type === "configure" && this.ready) {
        try {
          this._buildSession(msg);
          this.port.postMessage({ type: "configured" });
        } catch (err) {
          this.port.postMessage({ type: "error", message: errorText(err) });
        }
      } else if (msg.type === "setRootHz" && Number.isFinite(msg.rootHz) && msg.rootHz > 0) {
        this.rootHz = msg.rootHz;
      }
    };
  }

  _buildSession(msg) {
    if (this.session) {
      this.session.free();
      this.session = null;
    }
    this.session = new WasmPitchSession(
      this.sampleRateHz,
      this.frameSize,
      msg.minFreqHz ?? 40.0,
      msg.maxFreqHz ?? 1500.0,
      msg.maxPartials ?? 8,
      msg.noiseFloorDb ?? -65.0,
      msg.sclContents,
    );
    this.quietHops = 0;
    this.unstableHops = 0;
    this.idleState = null;
  }

  _copyWindow() {
    const ringLen = this.ring.length;
    const start = (this.writePos - this.frameSize + ringLen) % ringLen;
    if (start + this.frameSize <= ringLen) {
      this.windowScratch.set(this.ring.subarray(start, start + this.frameSize));
    } else {
      const firstLen = ringLen - start;
      this.windowScratch.set(this.ring.subarray(start, ringLen), 0);
      this.windowScratch.set(this.ring.subarray(0, this.frameSize - firstLen), firstLen);
    }
    return this.windowScratch;
  }

  _emitIdle(state, rmsDb) {
    if (state === "quiet") {
      this.quietHops += 1;
      this.unstableHops = 0;
      if (this.quietHops >= IDLE_HOP_THRESHOLD && this.idleState !== "quiet") {
        this.idleState = "quiet";
        this.port.postMessage({ type: "status", state: "quiet", rmsDb });
      }
    } else {
      this.unstableHops += 1;
      this.quietHops = 0;
      if (this.unstableHops >= IDLE_HOP_THRESHOLD && this.idleState !== "unstable") {
        this.idleState = "unstable";
        this.port.postMessage({ type: "status", state: "unstable", rmsDb });
      }
    }
  }

  process(inputs) {
    if (!this.ready || !this.session) {
      return true;
    }

    const channel = inputs[0]?.[0];
    if (!channel || channel.length === 0) {
      return true;
    }

    const ringLen = this.ring.length;
    for (let i = 0; i < channel.length; i++) {
      this.ring[this.writePos] = channel[i];
      this.writePos += 1;
      if (this.writePos === ringLen) {
        this.writePos = 0;
      }

      this.samplesSinceHop += 1;
      if (this.samplesSinceHop >= this.hopSize) {
        this.samplesSinceHop = 0;
        const window = this._copyWindow();
        try {
          const detected = this.session.process_frame(window, this.rootHz);
          if (detected) {
            this.quietHops = 0;
            this.unstableHops = 0;
            this.idleState = null;
            this.port.postMessage({
              type: "reading",
              f0Hz: this.session.f0_hz,
              inharmonicityB: this.session.inharmonicity_b,
              targetHz: this.session.target_hz,
              centsOffset: this.session.cents_offset,
              degree: this.session.degree,
              partialsUsed: this.session.partials_used,
              rmsDb: this.session.rms_db,
            });
          } else {
            this._emitIdle("quiet", this.session.rms_db);
          }
        } catch (err) {
          const text = errorText(err);
          if (NO_READING_ERRORS.some((name) => text.startsWith(name))) {
            this._emitIdle("unstable", null);
          } else {
            this.port.postMessage({ type: "error", message: text });
          }
        }
      }
    }

    return true;
  }
}

registerProcessor("truepitch-worklet", TruePitchWorkletProcessor);
