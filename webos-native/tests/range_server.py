#!/usr/bin/env python3
"""Serves a folder with byte ranges (Python's own server ignores them), for trying
the app's readers on local files. Run: python3 tests/range_server.py <folder> [port]"""
import http.server, os, sys

ROOT, PORT = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 8872
# With REQUIRE="Name: value" every request without that header is refused (a server that wants an add-on's headers).
NEED = os.environ.get("REQUIRE", "")

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if NEED:
            k, _, v = NEED.partition(":")
            if self.headers.get(k.strip(), "") != v.strip():
                self.send_error(403); return
        path = os.path.join(ROOT, os.path.basename(self.path.split("?")[0]))
        if not os.path.isfile(path):
            self.send_error(404); return
        size = os.path.getsize(path)
        rng = self.headers.get("Range", "")
        start, end = 0, size - 1
        if rng.startswith("bytes="):
            a, _, b = rng[6:].partition("-")
            start = int(a) if a else 0
            end = min(int(b), size - 1) if b else size - 1
            self.send_response(206)
            self.send_header("Content-Range", "bytes %d-%d/%d" % (start, end, size))
        else:
            self.send_response(200)
        self.send_header("Content-Length", str(end - start + 1))
        self.send_header("Accept-Ranges", "bytes")
        self.end_headers()
        with open(path, "rb") as f:
            f.seek(start)
            self.wfile.write(f.read(end - start + 1))
    def log_message(self, *a):
        pass

http.server.ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
