#!/usr/bin/env python3
"""Minimal local HTTP server for TruePitch web-harness and web PWA.

Serves web-harness/ (or --dir web) at http://127.0.0.1:8080/ without exposing
directory listings or the rest of the repository, and maps /test.wav to
./test.wav when present.
"""

import argparse
from functools import partial
from http import HTTPStatus
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
TEST_WAV = REPO_ROOT / "test.wav"


class HarnessHandler(SimpleHTTPRequestHandler):
    extensions_map = {
        **SimpleHTTPRequestHandler.extensions_map,
        ".js": "application/javascript",
        ".mjs": "application/javascript",
        ".json": "application/json",
        ".webmanifest": "application/manifest+json",
        ".svg": "image/svg+xml",
        ".wasm": "application/wasm",
    }

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def send_head(self):
        request_path = self.path.split("?", 1)[0].split("#", 1)[0]

        if request_path in ("/web-harness", "/web-harness/", "/web", "/web/"):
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
    parser = argparse.ArgumentParser(description="Serve TruePitch web directory")
    parser.add_argument("port", nargs="?", type=int, default=8080, help="Port to bind (default: 8080)")
    parser.add_argument("--dir", default="web-harness", help="Subdirectory to serve (default: web-harness)")
    args = parser.parse_args()

    serve_dir = (REPO_ROOT / args.dir).resolve()
    handler = partial(HarnessHandler, directory=str(serve_dir))
    with ThreadingHTTPServer(("127.0.0.1", args.port), handler) as server:
        print(f"Serving {args.dir}/ at http://127.0.0.1:{args.port}/ (Ctrl+C to stop)", flush=True)
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            print("\nStopped.", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
