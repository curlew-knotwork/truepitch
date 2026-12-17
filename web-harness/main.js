const TWELVE_TET_SCL = `! 12-TET test scale
12-TET
12
!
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
`;

async function compileWasmModule(wasmUrl) {
  const response = await fetch(wasmUrl);
  if (!response.ok) {
    throw new Error(`Failed to fetch Wasm module ${wasmUrl}: ${response.status}`);
  }
  if (typeof WebAssembly.compileStreaming === "function") {
    try {
      return await WebAssembly.compileStreaming(Promise.resolve(response.clone()));
    } catch {
      // Fallback when server omits application/wasm MIME type.
    }
  }
  const bytes = await response.arrayBuffer();
  return WebAssembly.compile(bytes);
}

async function step(label, fn) {
  try {
    return await fn();
  } catch (err) {
    throw new Error(`[${label}] ${err && err.message ? err.message : String(err)}`, { cause: err });
  }
}

export async function startFixtureHarness({
  wavUrl = new URL("../../test.wav", import.meta.url).href,
  wasmUrl = new URL("./pkg/truepitch_wasm_bg.wasm", import.meta.url).href,
  workletUrl = new URL("./pitch-worklet.js", import.meta.url).href,
  frameSize = 8192,
  hopSize = 4096,
  rootHz = 440.0,
  onReading = console.log,
  onError = console.error,
}) {
  const [module, wavResponse] = await step("fetch+compile", () =>
    Promise.all([compileWasmModule(wasmUrl), fetch(wavUrl)])
  );

  if (!wavResponse.ok) {
    throw new Error(`Failed to fetch WAV fixture ${wavUrl}: ${wavResponse.status}`);
  }

  const audioCtx = new AudioContext();
  const decoded = await step("decodeAudioData", async () =>
    audioCtx.decodeAudioData(await wavResponse.arrayBuffer())
  );

  // Single addModule: pitch-worklet.js imports ./worklet-polyfills.js itself, so
  // polyfills -> wasm glue -> registerProcessor run in one guaranteed order in
  // the same AudioWorkletGlobalScope as the node created below.
  await step("addModule", () => audioCtx.audioWorklet.addModule(workletUrl));
  const workletNode = new AudioWorkletNode(audioCtx, "truepitch-worklet", {
    numberOfInputs: 1,
    numberOfOutputs: 0,
    channelCount: 1,
    processorOptions: { frameSize, hopSize, rootHz },
  });

  await step("workletInit", () =>
    new Promise((resolve, reject) => {
    const timeoutId = setTimeout(() => {
      reject(new Error("Timed out waiting for worklet Wasm initialization"));
    }, 5000);

    workletNode.port.onmessage = (event) => {
      const data = event.data;
      if (!data) return;

      if (data.type === "ready") {
        clearTimeout(timeoutId);
        workletNode.port.onmessage = (msgEvent) => {
          const msg = msgEvent.data;
          if (!msg) return;
          if (msg.type === "reading") {
            onReading(msg);
          } else if (msg.type === "error") {
            onError(new Error(msg.message));
          }
        };
        resolve();
      } else if (data.type === "error") {
        clearTimeout(timeoutId);
        reject(new Error(data.message));
      }
    };

    workletNode.port.postMessage({
      type: "init",
      module,
      minFreqHz: 28.0,
      maxFreqHz: 1000.0,
      maxPartials: 8,
      noiseFloorDb: -65.0,
      sclContents: TWELVE_TET_SCL,
    });
  })
  );

  const source = audioCtx.createBufferSource();
  source.buffer = decoded;
  source.connect(workletNode);
  await audioCtx.resume();
  source.start();

  return {
    audioCtx,
    workletNode,
    source,
    async stop() {
      try {
        source.stop();
      } catch {
        // Ignore if already stopped.
      }
      source.disconnect();
      workletNode.disconnect();
      if (audioCtx.state !== "closed") {
        await audioCtx.close();
      }
    },
  };
}
