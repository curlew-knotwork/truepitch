#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 1 ]; then
  echo "Usage: $0 /path/to/audio.(wav|mp3)" >&2
  exit 2
fi

SRC_AUDIO="$1"
if [ ! -e "$SRC_AUDIO" ]; then
  echo "Path not found: $SRC_AUDIO" >&2
  exit 2
fi

ABS_SRC="$(cd "$(dirname "$SRC_AUDIO")" && pwd)/$(basename "$SRC_AUDIO")"
if [ ! -f "$ABS_SRC" ]; then
  echo "Not a regular file: $ABS_SRC" >&2
  exit 2
fi

TMP_DIR="$(mktemp -d)"
READY_WAV="$TMP_DIR/mono_pcm16.wav"

cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

ext="${ABS_SRC##*.}"
ext_lower="$(printf '%s' "$ext" | tr '[:upper:]' '[:lower:]')"

if command -v ffmpeg >/dev/null 2>&1; then
  ffmpeg -y -loglevel error -i "$ABS_SRC" -ac 1 -c:a pcm_s16le "$READY_WAV"
  TEST_WAV="$READY_WAV"
elif [ "$ext_lower" = "mp3" ]; then
  if command -v sox >/dev/null 2>&1; then
    sox "$ABS_SRC" -c 1 -b 16 -e signed-integer "$READY_WAV"
    TEST_WAV="$READY_WAV"
  elif command -v mpg123 >/dev/null 2>&1; then
    mpg123 -q -m -w "$READY_WAV" "$ABS_SRC"
    TEST_WAV="$READY_WAV"
  elif command -v cvlc >/dev/null 2>&1; then
    cvlc -I dummy --no-video --play-and-exit \
      --sout "#transcode{acodec=s16l,channels=1}:std{access=file,mux=wav,dst=${READY_WAV}}" \
      "$ABS_SRC" >/dev/null 2>&1
    TEST_WAV="$READY_WAV"
  else
    echo "No MP3 decoder found (install ffmpeg, sox, mpg123, or cvlc, or pass a mono 16/24-bit PCM .wav)" >&2
    exit 2
  fi
  if [ ! -s "$READY_WAV" ]; then
    echo "MP3 transcode produced an empty WAV file" >&2
    exit 2
  fi
else
  TEST_WAV="$ABS_SRC"
fi

TRUEPITCH_TEST_WAV="$TEST_WAV" cargo test -p truepitch-wasm --test fixtures optional_real_wav_fixture_check -- --nocapture
