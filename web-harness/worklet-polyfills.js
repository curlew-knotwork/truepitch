if (typeof globalThis.TextDecoder === "undefined") {
  class MinimalUtf8Decoder {
    decode(input = new Uint8Array(0)) {
      const bytes =
        input instanceof Uint8Array
          ? input
          : new Uint8Array(
              input.buffer ?? input,
              input.byteOffset ?? 0,
              input.byteLength ?? input.length ?? 0,
            );

      let out = "";
      for (let i = 0; i < bytes.length; ) {
        const b0 = bytes[i++];
        if (b0 < 0x80) {
          out += String.fromCharCode(b0);
        } else if ((b0 & 0xe0) === 0xc0 && i < bytes.length) {
          const b1 = bytes[i++];
          out += String.fromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f));
        } else if ((b0 & 0xf0) === 0xe0 && i + 1 < bytes.length) {
          const b1 = bytes[i++];
          const b2 = bytes[i++];
          out += String.fromCharCode(
            ((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f),
          );
        } else if ((b0 & 0xf8) === 0xf0 && i + 2 < bytes.length) {
          const b1 = bytes[i++];
          const b2 = bytes[i++];
          const b3 = bytes[i++];
          const cp =
            ((b0 & 0x07) << 18) |
            ((b1 & 0x3f) << 12) |
            ((b2 & 0x3f) << 6) |
            (b3 & 0x3f);
          out += String.fromCodePoint(cp);
        } else {
          out += "\ufffd";
        }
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
