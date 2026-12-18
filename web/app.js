import initWasm, { WasmPitchSession } from "./pkg/truepitch_wasm.js";
import { BUILTIN_SCALES, formatTargetLabel } from "./scales.js";

const STORAGE_KEY = "truepitch.settings.v1";
const WORKLET_URL = new URL("./pitch-worklet.js", import.meta.url).href;
const WASM_URL = new URL("./pkg/truepitch_wasm_bg.wasm", import.meta.url).href;

const dom = {
  toggleBtn: document.getElementById("toggle-btn"),
  statusBadge: document.getElementById("status-badge"),
  offlineBadge: document.getElementById("offline-badge"),
  tunerCard: document.querySelector(".tuner-card"),
  noteLabel: document.getElementById("note-label"),
  degreeLabel: document.getElementById("degree-label"),
  centsReadout: document.getElementById("cents-readout"),
  meter: document.querySelector(".meter"),
  meterNeedle: document.getElementById("meter-needle"),
  f0Value: document.getElementById("f0-value"),
  targetValue: document.getElementById("target-value"),
  bValue: document.getElementById("b-value"),
  partialsValue: document.getElementById("partials-value"),
  levelValue: document.getElementById("level-value"),
  srValue: document.getElementById("sr-value"),
  errorBanner: document.getElementById("error-banner"),
  scaleSelect: document.getElementById("scale-select"),
  sclFile: document.getElementById("scl-file"),
  rootHz: document.getElementById("root-hz"),
  noiseFloor: document.getElementById("noise-floor"),
  smoothingToggle: document.getElementById("smoothing-toggle"),
  scaleMeta: document.getElementById("scale-meta"),
  aboutBtn: document.getElementById("about-btn"),
  aboutDialog: document.getElementById("about-dialog"),
  aboutVersion: document.getElementById("about-version"),
  aboutBuilt: document.getElementById("about-built"),
};

let compiledWasmPromise = null;
let mainWasmReady = false;
let activeSession = null;
let smoothState = null;

function loadSettings() {
  const defaults = {
    scaleId: "12-tet",
    customSclName: "",
    customSclText: "",
    rootHz: 440.0,
    noiseFloorDb: -65,
    smoothing: true,
  };
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return defaults;
    return { ...defaults, ...JSON.parse(raw) };
  } catch {
    return defaults;
  }
}

const settings = loadSettings();

function saveSettings() {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // Ignore storage quota / privacy mode errors.
  }
}

function getActiveScale() {
  if (settings.scaleId === "custom" && settings.customSclText) {
    return {
      id: "custom",
      name: settings.customSclName || "Custom .scl",
      isTwelveTet: false,
      scl: settings.customSclText,
    };
  }
  return BUILTIN_SCALES.find((s) => s.id === settings.scaleId) ?? BUILTIN_SCALES[0];
}

function populateScaleSelect() {
  dom.scaleSelect.textContent = "";
  for (const scale of BUILTIN_SCALES) {
    const opt = document.createElement("option");
    opt.value = scale.id;
    opt.textContent = scale.name;
    dom.scaleSelect.append(opt);
  }
  if (settings.customSclText) {
    const opt = document.createElement("option");
    opt.value = "custom";
    opt.textContent = `Custom: ${settings.customSclName || "Loaded .scl"}`;
    dom.scaleSelect.append(opt);
  }
  dom.scaleSelect.value = getActiveScale().id;
  dom.scaleMeta.textContent = `Active scale: ${getActiveScale().name}`;
}

function setStatus(label, variant = "muted") {
  dom.statusBadge.textContent = label;
  dom.statusBadge.className = `badge badge-${variant}`;
}

function showError(message) {
  dom.errorBanner.textContent = message;
  dom.errorBanner.hidden = false;
}

function clearError() {
  dom.errorBanner.textContent = "";
  dom.errorBanner.hidden = true;
}

function updateOnlineBadge() {
  dom.offlineBadge.hidden = navigator.onLine;
}

async function getCompiledWasm() {
  if (!compiledWasmPromise) {
    compiledWasmPromise = (async () => {
      const response = await fetch(WASM_URL);
      if (!response.ok) {
        throw new Error(`Failed to load Wasm (${response.status})`);
      }
      if (typeof WebAssembly.compileStreaming === "function") {
        try {
          return await WebAssembly.compileStreaming(Promise.resolve(response.clone()));
        } catch {
          // Fallback if server omits application/wasm.
        }
      }
      return WebAssembly.compile(await response.arrayBuffer());
    })().catch((err) => {
      compiledWasmPromise = null;
      throw err;
    });
  }
  return compiledWasmPromise;
}

async function validateSclText(sclText) {
  const module = await getCompiledWasm();
  if (!mainWasmReady) {
    await initWasm({ module_or_path: module });
    mainWasmReady = true;
  }
  let probe = null;
  try {
    probe = new WasmPitchSession(48000, 8192, 28.0, 1500.0, 8, settings.noiseFloorDb, sclText);
  } finally {
    probe?.free();
  }
}

function renderReading(reading) {
  dom.tunerCard.classList.remove("is-quiet");
  setStatus("Tracking", "active");

  let cents = reading.centsOffset;
  let f0 = reading.f0Hz;
  if (settings.smoothing && smoothState && smoothState.degree === reading.degree) {
    const alpha = 0.35;
    cents = smoothState.cents + alpha * (cents - smoothState.cents);
    f0 = smoothState.f0 + alpha * (f0 - smoothState.f0);
  }
  smoothState = { degree: reading.degree, cents, f0 };

  const scale = getActiveScale();
  const label = formatTargetLabel(reading.targetHz, reading.degree, scale.isTwelveTet, settings.rootHz);
  dom.noteLabel.textContent = label;
  dom.degreeLabel.textContent = `Degree ${reading.degree}`;

  const sign = cents >= 0 ? "+" : "";
  dom.centsReadout.textContent = `${sign}${cents.toFixed(1)} ¢`;

  const absCents = Math.abs(cents);
  dom.centsReadout.classList.toggle("is-in-tune", absCents <= 3.0);
  dom.centsReadout.classList.toggle("is-near", absCents > 3.0 && absCents <= 10.0);
  dom.meterNeedle.classList.toggle("is-in-tune", absCents <= 3.0);

  const clamped = Math.max(-50, Math.min(50, cents));
  const pct = 50 + clamped;
  dom.meterNeedle.style.left = `${pct.toFixed(2)}%`;
  dom.meter.setAttribute("aria-valuenow", clamped.toFixed(1));

  dom.f0Value.textContent = `${f0.toFixed(2)} Hz`;
  dom.targetValue.textContent = `${reading.targetHz.toFixed(2)} Hz`;
  dom.bValue.textContent = reading.inharmonicityB.toExponential(2);
  dom.partialsValue.textContent = Number.isFinite(reading.partialsUsed) ? String(reading.partialsUsed) : "--";
  dom.levelValue.textContent = formatDb(reading.rmsDb);
}

function formatDb(rmsDb) {
  if (!Number.isFinite(rmsDb)) return "-inf dBFS";
  return `${rmsDb.toFixed(1)} dBFS`;
}

function resetReadout() {
  smoothState = null;
  dom.tunerCard.classList.remove("is-quiet");
  dom.noteLabel.textContent = "--";
  dom.degreeLabel.textContent = "Degree --";
  dom.centsReadout.textContent = "0.0 ¢";
  dom.centsReadout.classList.remove("is-in-tune", "is-near");
  dom.meterNeedle.classList.remove("is-in-tune");
  dom.meterNeedle.style.left = "50%";
  dom.meter.setAttribute("aria-valuenow", "0");
  dom.f0Value.textContent = "-- Hz";
  dom.targetValue.textContent = "-- Hz";
  dom.bValue.textContent = "--";
  dom.partialsValue.textContent = "--";
  dom.levelValue.textContent = "-- dBFS";
  dom.srValue.textContent = "-- Hz";
}

function workletConfigPayload() {
  return {
    minFreqHz: 28.0,
    maxFreqHz: 1500.0,
    maxPartials: 8,
    noiseFloorDb: settings.noiseFloorDb,
    sclContents: getActiveScale().scl,
  };
}

async function startTuner() {
  clearError();
  dom.toggleBtn.disabled = true;
  setStatus("Starting...", "muted");

  let audioCtx = null;
  let stream = null;
  try {
    if (!navigator.mediaDevices?.getUserMedia) {
      throw new Error("Microphone capture requires a secure context (http://127.0.0.1 or https://).");
    }
    audioCtx = new AudioContext();
    const [module, mediaStream] = await Promise.all([
      getCompiledWasm(),
      navigator.mediaDevices.getUserMedia({
        audio: {
          echoCancellation: false,
          noiseSuppression: false,
          autoGainControl: false,
        },
      }),
    ]);
    stream = mediaStream;
    const frameSize = 16384;
    const hopSize = 2048;

    await audioCtx.audioWorklet.addModule(WORKLET_URL);
    const workletNode = new AudioWorkletNode(audioCtx, "truepitch-worklet", {
      numberOfInputs: 1,
      numberOfOutputs: 0,
      channelCount: 1,
      processorOptions: {
        frameSize,
        hopSize,
        rootHz: settings.rootHz,
      },
    });

    await new Promise((resolve, reject) => {
      const timeoutId = setTimeout(() => {
        reject(new Error("Timed out initializing audio worklet"));
      }, 5000);

      workletNode.port.onmessage = (event) => {
        const msg = event.data;
        if (!msg) return;
        if (msg.type === "ready") {
          clearTimeout(timeoutId);
          workletNode.port.onmessage = handleWorkletMessage;
          resolve();
        } else if (msg.type === "error") {
          clearTimeout(timeoutId);
          reject(new Error(msg.message));
        }
      };

      workletNode.port.postMessage({
        type: "init",
        module,
        ...workletConfigPayload(),
      });
    });

    const source = audioCtx.createMediaStreamSource(stream);
    source.connect(workletNode);
    await audioCtx.resume();

    activeSession = {
      audioCtx,
      stream,
      source,
      workletNode,
    };
    dom.toggleBtn.textContent = "Stop Tuner";
    dom.toggleBtn.classList.add("is-running");
    dom.srValue.textContent = `${audioCtx.sampleRate} Hz`;
    setStatus("Listening", "muted");
  } catch (err) {
    if (stream) {
      for (const track of stream.getTracks()) track.stop();
    }
    if (audioCtx && audioCtx.state !== "closed") {
      await audioCtx.close();
    }
    showError(err instanceof Error ? err.message : String(err));
    setStatus("Error", "error");
  } finally {
    dom.toggleBtn.disabled = false;
  }
}

async function stopTuner() {
  const current = activeSession;
  activeSession = null;
  if (current) {
    current.source.disconnect();
    current.workletNode.disconnect();
    for (const track of current.stream.getTracks()) {
      track.stop();
    }
    if (current.audioCtx.state !== "closed") {
      await current.audioCtx.close();
    }
  }
  dom.toggleBtn.textContent = "Start Tuner";
  dom.toggleBtn.classList.remove("is-running");
  setStatus("Ready", "muted");
  resetReadout();
}

function handleWorkletMessage(event) {
  const msg = event.data;
  if (!msg) return;

  if (msg.type === "reading") {
    clearError();
    renderReading(msg);
  } else if (msg.type === "status") {
    smoothState = null;
    dom.tunerCard.classList.add("is-quiet");
    if (msg.rmsDb !== null && msg.rmsDb !== undefined) {
      dom.levelValue.textContent = formatDb(msg.rmsDb);
    }
    setStatus(msg.state === "quiet" ? "Quiet" : "Searching", msg.state === "quiet" ? "muted" : "warn");
  } else if (msg.type === "configured") {
    clearError();
  } else if (msg.type === "error") {
    showError(msg.message);
    setStatus("Error", "error");
  }
}

function reconfigureRunningWorklet() {
  if (!activeSession) return;
  activeSession.workletNode.port.postMessage({
    type: "configure",
    ...workletConfigPayload(),
  });
}

dom.toggleBtn.addEventListener("click", async () => {
  if (activeSession) {
    await stopTuner();
  } else {
    await startTuner();
  }
});

dom.scaleSelect.addEventListener("change", () => {
  clearError();
  settings.scaleId = dom.scaleSelect.value;
  saveSettings();
  dom.scaleMeta.textContent = `Active scale: ${getActiveScale().name}`;
  smoothState = null;
  reconfigureRunningWorklet();
});

dom.sclFile.addEventListener("change", async () => {
  const file = dom.sclFile.files?.[0];
  if (!file) return;
  try {
    const text = await file.text();
    await validateSclText(text);
    clearError();
    settings.scaleId = "custom";
    settings.customSclName = file.name;
    settings.customSclText = text;
    saveSettings();
    populateScaleSelect();
    smoothState = null;
    reconfigureRunningWorklet();
  } catch (err) {
    showError(`Invalid .scl file (${file.name}): ${err instanceof Error ? err.message : String(err)}`);
  } finally {
    dom.sclFile.value = "";
  }
});

dom.rootHz.addEventListener("change", () => {
  const val = Number(dom.rootHz.value);
  if (!Number.isFinite(val) || val < 20 || val > 2000) {
    dom.rootHz.value = String(settings.rootHz);
    return;
  }
  settings.rootHz = val;
  saveSettings();
  if (activeSession) {
    activeSession.workletNode.port.postMessage({ type: "setRootHz", rootHz: val });
  }
});

dom.noiseFloor.addEventListener("change", () => {
  const val = Number(dom.noiseFloor.value);
  if (!Number.isFinite(val) || val < -90 || val > -10) {
    dom.noiseFloor.value = String(settings.noiseFloorDb);
    return;
  }
  settings.noiseFloorDb = val;
  saveSettings();
  reconfigureRunningWorklet();
});

dom.smoothingToggle.addEventListener("change", () => {
  settings.smoothing = dom.smoothingToggle.checked;
  if (!settings.smoothing) smoothState = null;
  saveSettings();
});

function setupAbout() {
  // Without <dialog> support (iOS Safari before 15.4) there is nothing to open.
  if (typeof dom.aboutDialog.showModal !== "function") {
    dom.aboutBtn.hidden = true;
    return;
  }
  // The build script stamps these two attributes on the published copy. A plain
  // checkout leaves them empty, so say so rather than invent a version.
  dom.aboutVersion.textContent = dom.aboutDialog.dataset.version || "development build";
  dom.aboutBuilt.textContent = dom.aboutDialog.dataset.built || "unknown";
  dom.aboutBtn.addEventListener("click", () => dom.aboutDialog.showModal());
  // The dialog has no padding of its own, so a click on it itself is a click on the backdrop.
  dom.aboutDialog.addEventListener("click", (event) => {
    if (event.target === dom.aboutDialog) dom.aboutDialog.close();
  });
}

dom.rootHz.value = String(settings.rootHz);
dom.noiseFloor.value = String(settings.noiseFloorDb);
dom.smoothingToggle.checked = settings.smoothing;
populateScaleSelect();
setupAbout();
updateOnlineBadge();

window.addEventListener("online", updateOnlineBadge);
window.addEventListener("offline", updateOnlineBadge);

if ("serviceWorker" in navigator) {
  navigator.serviceWorker.register("./sw.js").catch((err) => {
    console.warn("Service worker registration failed:", err);
  });
}
