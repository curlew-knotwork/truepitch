#!/usr/bin/env python3
"""Minimal local HTTP server for TruePitch's web-harness.

Serves web-harness/ at http://127.0.0.1:8080/ without exposing directory
listings or the rest of the repository, and maps /test.wav to ./test.wav
when present.
"""

from functools import partial
from http import HTTPStatus
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import sys

REPO_ROOT = Path(__file__).resolve().parent.parent
HARNESS_DIR = REPO_ROOT / "web-harness"
TEST_WAV = REPO_ROOT / "test.wav"


class HarnessHandler(SimpleHTTPRequestHandler):
    extensions_map = {
        **SimpleHTTPRequestHandler.extensions_map,
        ".js": "application/javascript",
        ".mjs": "application/javascript",
        ".wasm": "application/wasm",
    }

    def send_head(self):
        request_path = self.path.split("?", 1)[0].split("#", 1)[0]

        if request_path in ("/web-harness", "/web-harness/"):
            self.send_response(HTTPStatus.FOUND)
            self.send_header("Location", "/")
            self.end_headers()
            return None

        if request_path == "/test.wav":
            if not TEST_WAV.is_file():
                self.send_error(HTTPStatus.NOT_FOUND, "test.wav not found (run `make fixture ... OUT=./test.wav`)")
                return None
            return self._serve_file(TEST_WAV, "audio/wav")

        return super().send_head()

    def list_directory(self, path):
        self.send_error(HTTPStatus.NOT_FOUND, "Directory listing disabled")
        return None

    def _serve_file(self, file_path: Path, content_type: str):
        try:
            f = file_path.open("rb")
        except OSError:
            self.send_error(HTTPStatus.NOT_FOUND, "File not found")
            return None
        try:
            stat = file_path.stat()
            self.send_response(HTTPStatus.OK)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(stat.st_size))
            self.end_headers()
            return f
        except Exception:
            f.close()
            raise


def main() -> int:
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8080
    handler = partial(HarnessHandler, directory=str(HARNESS_DIR))
    with ThreadingHTTPServer(("127.0.0.1", port), handler) as server:
        print(f"Serving TruePitch web-harness at http://127.0.0.1:{port}/ (Ctrl+C to stop)", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            print("\nStopped.", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
