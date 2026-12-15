#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 1 ] || [ "$#" -gt 3 ]; then
  echo "Usage: $0 <audio-url> [output.wav] [sample_rate_hz]" >&2
  exit 2
fi

AUDIO_URL="$1"
OUT_WAV="${2:-}"
SAMPLE_RATE="${3:-}"

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

# Preserve URL path extension if present so fallback decoders can inspect it.
url_path="${AUDIO_URL%%\?*}"
ext="${url_path##*.}"
if [ "$ext" = "$url_path" ] || [ -z "$ext" ] || [ "${#ext}" -gt 5 ]; then
  ext="bin"
fi
RAW_AUDIO="$TMP_DIR/downloaded.${ext}"

if [ -n "$OUT_WAV" ]; then
  mkdir -p "$(dirname "$OUT_WAV")"
  READY_WAV="$OUT_WAV"
else
  READY_WAV="$TMP_DIR/mono_pcm16.wav"
fi

if command -v wget >/dev/null 2>&1; then
  wget -q --show-progress -O "$RAW_AUDIO" "$AUDIO_URL"
elif command -v curl >/dev/null 2>&1; then
  curl -fsSL "$AUDIO_URL" -o "$RAW_AUDIO"
else
  echo "Neither wget nor curl found" >&2
  exit 2
fi

if [ ! -s "$RAW_AUDIO" ]; then
  echo "Downloaded file is empty: $AUDIO_URL" >&2
  exit 2
fi

if command -v ffmpeg >/dev/null 2>&1; then
  if [ -n "$SAMPLE_RATE" ]; then
    ffmpeg -y -loglevel error -i "$RAW_AUDIO" -ac 1 -ar "$SAMPLE_RATE" -c:a pcm_s16le "$READY_WAV"
  else
    ffmpeg -y -loglevel error -i "$RAW_AUDIO" -ac 1 -c:a pcm_s16le "$READY_WAV"
  fi
elif command -v sox >/dev/null 2>&1; then
  if [ -n "$SAMPLE_RATE" ]; then
    sox "$RAW_AUDIO" -c 1 -b 16 -e signed-integer "$READY_WAV" rate "$SAMPLE_RATE"
  else
    sox "$RAW_AUDIO" -c 1 -b 16 -e signed-integer "$READY_WAV"
  fi
elif command -v mpg123 >/dev/null 2>&1; then
  if [ -n "$SAMPLE_RATE" ]; then
    mpg123 -q -m -r "$SAMPLE_RATE" -w "$READY_WAV" "$RAW_AUDIO"
  else
    mpg123 -q -m -w "$READY_WAV" "$RAW_AUDIO"
  fi
elif command -v cvlc >/dev/null 2>&1; then
  if [ -n "$SAMPLE_RATE" ]; then
    cvlc -I dummy --no-video --play-and-exit \
      --sout "#transcode{acodec=s16l,channels=1,samplerate=${SAMPLE_RATE}}:std{access=file,mux=wav,dst=${READY_WAV}}" \
      "$RAW_AUDIO" >/dev/null 2>&1
  else
    cvlc -I dummy --no-video --play-and-exit \
      --sout "#transcode{acodec=s16l,channels=1}:std{access=file,mux=wav,dst=${READY_WAV}}" \
      "$RAW_AUDIO" >/dev/null 2>&1
  fi
else
  echo "No audio decoder found (install ffmpeg, sox, mpg123, or cvlc)" >&2
  exit 2
fi

if [ ! -s "$READY_WAV" ]; then
  echo "Transcoding produced an empty WAV file: $READY_WAV" >&2
  exit 2
fi

TRUEPITCH_TEST_WAV="$READY_WAV" cargo test -p truepitch-wasm --test fixtures optional_real_wav_fixture_check -- --nocapture
