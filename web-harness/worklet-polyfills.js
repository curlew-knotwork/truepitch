// Polyfills for globals that AudioWorkletGlobalScope does not provide but the
// wasm-bindgen glue (pkg/truepitch_wasm.js) needs at module-evaluation time.
// pitch-worklet.js imports this file first, so it always runs before the glue.

if (typeof globalThis.TextDecoder === "undefined") {
  const REPLACEMENT = "\ufffd";

  const toBytes = (input) => {
    if (input === undefined) {
      return new Uint8Array(0);
    }
    if (ArrayBuffer.isView(input)) {
      return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
    }
    return new Uint8Array(input);
  };

  // UTF-8 only, following the WHATWG decoder algorithm (no streaming support).
  class MinimalUtf8Decoder {
    #fatal;
    #ignoreBOM;

    constructor(label = "utf-8", options = {}) {
      const normalized = String(label).trim().toLowerCase();
      if (normalized !== "utf-8" && normalized !== "utf8" && normalized !== "unicode-1-1-utf-8") {
        throw new RangeError(`The encoding label provided ('${label}') is invalid.`);
      }
      this.#fatal = Boolean(options?.fatal);
      this.#ignoreBOM = Boolean(options?.ignoreBOM);
    }

    get encoding() {
      return "utf-8";
    }

    get fatal() {
      return this.#fatal;
    }

    get ignoreBOM() {
      return this.#ignoreBOM;
    }

    decode(input) {
      const bytes = toBytes(input);
      let out = "";
      let codePoint = 0;
      let needed = 0;
      let seen = 0;
      let lower = 0x80;
      let upper = 0xbf;

      const fail = () => {
        if (this.#fatal) {
          throw new TypeError("The encoded data was not valid for encoding utf-8");
        }
        out += REPLACEMENT;
      };

      let i = 0;
      while (i < bytes.length) {
        const b = bytes[i];
        if (needed === 0) {
          i += 1;
          if (b <= 0x7f) {
            out += String.fromCharCode(b);
          } else if (b >= 0xc2 && b <= 0xdf) {
            needed = 1;
            codePoint = b & 0x1f;
          } else if (b >= 0xe0 && b <= 0xef) {
            if (b === 0xe0) lower = 0xa0;
            if (b === 0xed) upper = 0x9f;
            needed = 2;
            codePoint = b & 0x0f;
          } else if (b >= 0xf0 && b <= 0xf4) {
            if (b === 0xf0) lower = 0x90;
            if (b === 0xf4) upper = 0x8f;
            needed = 3;
            codePoint = b & 0x07;
          } else {
            fail();
          }
        } else if (b < lower || b > upper) {
          // Invalid continuation: emit U+FFFD and re-process this byte as a lead byte.
          codePoint = 0;
          needed = 0;
          seen = 0;
          lower = 0x80;
          upper = 0xbf;
          fail();
        } else {
          lower = 0x80;
          upper = 0xbf;
          codePoint = (codePoint << 6) | (b & 0x3f);
          seen += 1;
          i += 1;
          if (seen === needed) {
            out += String.fromCodePoint(codePoint);
            codePoint = 0;
            needed = 0;
            seen = 0;
          }
        }
      }

      if (needed !== 0) {
        fail();
      }

      if (!this.#ignoreBOM && out.charCodeAt(0) === 0xfeff) {
        out = out.slice(1);
      }
      return out;
    }
  }

  globalThis.TextDecoder = MinimalUtf8Decoder;
}

if (typeof globalThis.TextEncoder === "undefined") {
  class MinimalUtf8Encoder {
    get encoding() {
      return "utf-8";
    }

    encode(input = "") {
      const str = String(input);
      const buf = new Uint8Array(str.length * 3);
      const { written } = this.encodeInto(str, buf);
      return buf.slice(0, written);
    }

    encodeInto(source = "", destination) {
      const str = String(source);
      const destLen = destination.length;
      let read = 0;
      let written = 0;

      for (let i = 0; i < str.length; ) {
        const c1 = str.charCodeAt(i);
        let cp;
        let units = 1;

        if (c1 >= 0xd800 && c1 <= 0xdbff) {
          const c2 = i + 1 < str.length ? str.charCodeAt(i + 1) : 0;
          if (c2 >= 0xdc00 && c2 <= 0xdfff) {
            cp = 0x10000 + (((c1 - 0xd800) << 10) | (c2 - 0xdc00));
            units = 2;
          } else {
            cp = 0xfffd;
          }
        } else if (c1 >= 0xdc00 && c1 <= 0xdfff) {
          cp = 0xfffd;
        } else {
          cp = c1;
        }

        const byteLen = cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
        if (written + byteLen > destLen) {
          break;
        }

        if (byteLen === 1) {
          destination[written++] = cp;
        } else if (byteLen === 2) {
          destination[written++] = 0xc0 | (cp >> 6);
          destination[written++] = 0x80 | (cp & 0x3f);
        } else if (byteLen === 3) {
          destination[written++] = 0xe0 | (cp >> 12);
          destination[written++] = 0x80 | ((cp >> 6) & 0x3f);
          destination[written++] = 0x80 | (cp & 0x3f);
        } else {
          destination[written++] = 0xf0 | (cp >> 18);
          destination[written++] = 0x80 | ((cp >> 12) & 0x3f);
          destination[written++] = 0x80 | ((cp >> 6) & 0x3f);
          destination[written++] = 0x80 | (cp & 0x3f);
        }

        i += units;
        read += units;
      }

      return { read, written };
    }
  }

  globalThis.TextEncoder = MinimalUtf8Encoder;
}
