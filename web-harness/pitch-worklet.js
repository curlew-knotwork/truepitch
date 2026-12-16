// Must stay the first import: module imports evaluate in order, so this
// guarantees TextEncoder/TextDecoder exist before the wasm-bindgen glue runs
// (AudioWorkletGlobalScope provides neither).
import "./worklet-polyfills.js";
import init, { WasmPitchSession } from "./pkg/truepitch_wasm.js";

// Per-frame outcomes that simply mean "no usable pitch in this frame" (decaying
// or noisy strings hit these constantly). They are not worth reporting.
const NO_READING_ERRORS = ["InsufficientPartials", "UnphysicalInharmonicity"];

function errorText(err) {
  return err instanceof Error ? err.message : String(err);
}

class TruePitchWorkletProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();

    const cfg = options?.processorOptions ?? {};
    this.frameSize = cfg.frameSize ?? 8192;
    this.hopSize = cfg.hopSize ?? 4096;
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

    this.port.onmessage = async (event) => {
      const msg = event.data;
      if (!msg || typeof msg.type !== "string") {
        return;
      }

      if (msg.type === "init") {
        try {
          if (!this.ready) {
            await init({ module_or_path: msg.module });
            this.session = new WasmPitchSession(
              this.sampleRateHz,
              this.frameSize,
              msg.minFreqHz ?? 40.0,
              msg.maxFreqHz ?? 1000.0,
              msg.maxPartials ?? 8,
              msg.noiseFloorDb ?? -65.0,
              msg.sclContents,
            );
            this.ready = true;
          }
          this.port.postMessage({
            type: "ready",
            sampleRateHz: this.sampleRateHz,
          });
        } catch (err) {
          this.port.postMessage({
            type: "error",
            message: errorText(err),
          });
        }
      } else if (msg.type === "setRootHz" && Number.isFinite(msg.rootHz) && msg.rootHz > 0) {
        this.rootHz = msg.rootHz;
      }
    };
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
        let detected = false;
        try {
          detected = this.session.process_frame(window, this.rootHz);
        } catch (err) {
          // An uncaught throw in process() permanently kills the processor.
          const text = errorText(err);
          if (!NO_READING_ERRORS.some((name) => text.startsWith(name))) {
            this.port.postMessage({ type: "error", message: text });
          }
        }

        if (detected) {
          this.port.postMessage({
            type: "reading",
            hasReading: this.session.has_reading,
            f0Hz: this.session.f0_hz,
            inharmonicityB: this.session.inharmonicity_b,
            targetHz: this.session.target_hz,
            centsOffset: this.session.cents_offset,
            degree: this.session.degree,
          });
        }
      }
    }

    return true;
  }
}

registerProcessor("truepitch-worklet", TruePitchWorkletProcessor);
