#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 1 ]; then
  echo "Usage: $0 <wav-url>" >&2
  exit 2
fi

WAV_URL="$1"
TMP_DIR="$(mktemp -d)"
RAW_WAV="$TMP_DIR/downloaded.wav"
READY_WAV="$TMP_DIR/mono_pcm16.wav"

cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

wget -q --show-progress -O "$RAW_WAV" "$WAV_URL"

if command -v ffmpeg >/dev/null 2>&1; then
  ffmpeg -y -loglevel error -i "$RAW_WAV" -ac 1 -c:a pcm_s16le "$READY_WAV"
else
  READY_WAV="$RAW_WAV"
fi

TRUEPITCH_TEST_WAV="$READY_WAV" cargo test -p truepitch-wasm --test fixtures optional_real_wav_fixture_check -- --nocapture
