#!/usr/bin/env python3
"""A stand-in for a computer's Nebula sharing its downloads with the TV: health, the list, one
copy (any local file) with ranges. Run: python3 tests/fake_pc.py <video file> [port]"""
import http.server, json, os, sys

VIDEO, PORT, TOKEN, KEY = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 7788, "fixture-token", "0123456789abcdef"

class H(http.server.BaseHTTPRequestHandler):
    def send_json(self, body):
        data = json.dumps(body).encode()
        self.send_response(200); self.send_header("content-type", "application/json"); self.send_header("content-length", str(len(data))); self.end_headers(); self.wfile.write(data)
    def do_GET(self):
        path, _, q = self.path.partition("?")
        if ("k=" + TOKEN) not in q:
            self.send_error(403); return
        if path == "/relay/healthz":
            return self.send_json({"ok": True, "name": "Fixture PC", "dl": {"v": 1}})
        if path == "/relay/dl/list":
            return self.send_json({"items": [{"key": KEY, "id": "tt0816692", "type": "movie", "name": "Interstellar", "ext": ".mkv", "streamName": "Fixture", "poster": "https://images.metahub.space/poster/medium/tt0816692/img"}]})
        if path == "/relay/dl/%s/video.mkv" % KEY:
            size = os.path.getsize(VIDEO); start, end = 0, size - 1
            rng = self.headers.get("Range", "")
            if rng.startswith("bytes="):
                a, _, b = rng[6:].partition("-"); start = int(a or 0); end = min(int(b), size - 1) if b else size - 1
                self.send_response(206); self.send_header("Content-Range", "bytes %d-%d/%d" % (start, end, size))
            else:
                self.send_response(200)
            self.send_header("Content-Length", str(end - start + 1)); self.send_header("Accept-Ranges", "bytes"); self.end_headers()
            with open(VIDEO, "rb") as f:
                f.seek(start); self.wfile.write(f.read(end - start + 1))
            return
        self.send_error(404)
    def log_message(self, *a):
        pass

http.server.ThreadingHTTPServer(("0.0.0.0", PORT), H).serve_forever()
