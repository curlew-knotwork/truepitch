#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 1 ] || [ "$#" -gt 3 ]; then
  echo "Usage: $0 /path/to/audio.(wav|mp3) [output.wav] [sample_rate_hz]" >&2
  exit 2
fi

SRC_AUDIO="$1"
OUT_WAV="${2:-}"
SAMPLE_RATE="${3:-}"

if [ ! -e "$SRC_AUDIO" ]; then
  echo "Path not found: $SRC_AUDIO" >&2
  exit 2
fi

ABS_SRC="$(cd "$(dirname "$SRC_AUDIO")" && pwd)/$(basename "$SRC_AUDIO")"
if [ ! -f "$ABS_SRC" ]; then
  echo "Not a regular file: $ABS_SRC" >&2
  exit 2
fi

TMP_DIR=""
cleanup() {
  if [ -n "$TMP_DIR" ] && [ -d "$TMP_DIR" ]; then
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT

if [ -n "$OUT_WAV" ]; then
  mkdir -p "$(dirname "$OUT_WAV")"
  READY_WAV="$OUT_WAV"
else
  TMP_DIR="$(mktemp -d)"
  READY_WAV="$TMP_DIR/mono_pcm16.wav"
fi

ext="${ABS_SRC##*.}"
ext_lower="$(printf '%s' "$ext" | tr '[:upper:]' '[:lower:]')"

if command -v ffmpeg >/dev/null 2>&1; then
  if [ -n "$SAMPLE_RATE" ]; then
    ffmpeg -y -loglevel error -i "$ABS_SRC" -ac 1 -ar "$SAMPLE_RATE" -c:a pcm_s16le "$READY_WAV"
  else
    ffmpeg -y -loglevel error -i "$ABS_SRC" -ac 1 -c:a pcm_s16le "$READY_WAV"
  fi
  TEST_WAV="$READY_WAV"
elif [ "$ext_lower" = "mp3" ]; then
  if command -v sox >/dev/null 2>&1; then
    if [ -n "$SAMPLE_RATE" ]; then
      sox "$ABS_SRC" -c 1 -b 16 -e signed-integer "$READY_WAV" rate "$SAMPLE_RATE"
    else
      sox "$ABS_SRC" -c 1 -b 16 -e signed-integer "$READY_WAV"
    fi
    TEST_WAV="$READY_WAV"
  elif command -v mpg123 >/dev/null 2>&1; then
    if [ -n "$SAMPLE_RATE" ]; then
      mpg123 -q -m -r "$SAMPLE_RATE" -w "$READY_WAV" "$ABS_SRC"
    else
      mpg123 -q -m -w "$READY_WAV" "$ABS_SRC"
    fi
    TEST_WAV="$READY_WAV"
  elif command -v cvlc >/dev/null 2>&1; then
    if [ -n "$SAMPLE_RATE" ]; then
      cvlc -I dummy --no-video --play-and-exit \
        --sout "#transcode{acodec=s16l,channels=1,samplerate=${SAMPLE_RATE}}:std{access=file,mux=wav,dst=${READY_WAV}}" \
        "$ABS_SRC" >/dev/null 2>&1
    else
      cvlc -I dummy --no-video --play-and-exit \
        --sout "#transcode{acodec=s16l,channels=1}:std{access=file,mux=wav,dst=${READY_WAV}}" \
        "$ABS_SRC" >/dev/null 2>&1
    fi
    TEST_WAV="$READY_WAV"
  else
    echo "No MP3 decoder found (install ffmpeg, sox, mpg123, or cvlc, or pass a mono 16/24-bit PCM .wav)" >&2
    exit 2
  fi
  if [ ! -s "$READY_WAV" ]; then
    echo "WAV transcode produced an empty file: $READY_WAV" >&2
    exit 2
  fi
elif [ -n "$OUT_WAV" ] || [ -n "$SAMPLE_RATE" ]; then
  if command -v sox >/dev/null 2>&1; then
    if [ -n "$SAMPLE_RATE" ]; then
      sox "$ABS_SRC" -c 1 -b 16 -e signed-integer "$READY_WAV" rate "$SAMPLE_RATE"
    else
      sox "$ABS_SRC" -c 1 -b 16 -e signed-integer "$READY_WAV"
    fi
    TEST_WAV="$READY_WAV"
  else
    echo "Resampling or writing a separate WAV requires ffmpeg or sox" >&2
    exit 2
  fi
else
  TEST_WAV="$ABS_SRC"
fi

TRUEPITCH_TEST_WAV="$TEST_WAV" cargo test -p truepitch-wasm --test fixtures optional_real_wav_fixture_check -- --nocapture
