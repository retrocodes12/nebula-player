#!/usr/bin/env python3
"""A tiny add-on for development: it answers streams and subtitles for any
movie or episode, so the stream list and the player can be tried without a
real stream add-on. An episode's rows carry file names and a release mark, the
way real add-ons do, so "next episode in the same release" can be tried.
Run: python3 tests/fixture_addon.py [port]   then add http://127.0.0.1:<port> as an add-on."""
import http.server, json, sys, urllib.parse

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8870
MANIFEST = {"id": "dev.nebula.fixture", "version": "1.1.0", "name": "Fixture Streams", "resources": ["stream", "subtitles", "catalog"],
            "types": ["movie", "series", "tv"], "idPrefixes": ["tt", "fx"], "catalogs": [{"type": "tv", "id": "fixture.events", "name": "Events"},
            {"type": "movie", "id": "fixture.films", "name": "Fixture Films", "extra": [{"name": "genre", "options": ["Action", "Science Fiction", "Drama"]}, {"name": "skip"}]}], "logo": "https://play.rifflehq.in/site/icon.png",
            "behaviorHints": {"configurable": True}}
CLIP = "https://play.rifflehq.in/site/promo.mp4"

# A second argument names the add-on (several fixtures with long names test how chips wrap and slide).
if len(sys.argv) > 2:
    MANIFEST["name"] = sys.argv[2]


def streams(ident):
    parts = ident.split(":")
    tag = "S%02dE%02d." % (int(parts[1]), int(parts[2])) if len(parts) == 3 else "2026."
    return {"streams": [
        {"name": "Fixture\n4k DV | HDR", "title": "Nebula.Promo.%sUHD.BluRay.2160p.TrueHD.7.1.Atmos.DV.HEVC.REMUX-NEBULA.mkv\n👤 154 💾 53.75 GB ⚙️ Fixture" % tag, "url": CLIP + "?row=2160",
         "behaviorHints": {"filename": "Nebula.Promo.%sUHD.BluRay.2160p.TrueHD.7.1.Atmos.DV.HEVC.REMUX-NEBULA.mkv" % tag, "bingeGroup": "fixture-2160-remux"},
         "subtitles": [{"lang": "eng", "url": "http://127.0.0.1:%d/sub/own.srt" % PORT}]},
        {"name": "Fixture\n1080p", "title": "Nebula.Promo.%s1080p.AMZN.WEB-DL.DDP5.1.H.264-NEBULA.mp4\n👤 61 💾 12.4 GB" % tag, "url": CLIP + "?row=1080",
         "behaviorHints": {"filename": "Nebula.Promo.%s1080p.AMZN.WEB-DL.DDP5.1.H.264-NEBULA.mp4" % tag}},
        {"name": "Fixture\nTorrent", "title": "Nebula.Promo.%s720p.HDTV.x264-GRP\n👤 9 💾 700 MB" % tag, "infoHash": "0123456789abcdef0123456789abcdef01234567"},
        {"name": "Fixture\nSite", "title": "Watch on the site", "externalUrl": "https://example.org/watch"},
    ]}

def events():
    """A schedule: a live channel and matches around now, in UTC as add-ons write them."""
    import datetime
    now = datetime.datetime.now(datetime.timezone.utc).replace(second=0, microsecond=0)
    at = lambda m: (now + datetime.timedelta(minutes=m)).strftime("%Y-%m-%d %H:%M")
    ev = lambda i, name, g, m: {"id": "fx%d" % i, "type": "tv", "name": name, "genre": g, "releaseInfo": at(m), "poster": "https://play.rifflehq.in/site/icon.png"}
    return {"metas": [{"id": "fx0", "type": "tv", "name": "Fixture News", "genre": "News", "isLive": True, "releaseInfo": "LIVE", "poster": "https://play.rifflehq.in/site/icon.png"},
        ev(1, "City v United", "Football", -40), ev(2, "Rovers v Albion", "Football", -10), ev(3, "Late Kick-off", "Football", 90),
        ev(4, "Semi-final", "Tennis", 20), ev(5, "Final", "Tennis", 200)]}

FILMS = [("Action", 30), ("Science Fiction", 25), ("Drama", 7)]

def films(extra):
    """A catalog Discover can narrow by genre and walk page by page (20 a page, as many add-ons send)."""
    args = dict(p.split("=", 1) for p in extra.split("&") if "=" in p)
    genre, skip = args.get("genre"), int(args.get("skip", "0") or 0)
    every = [{"id": "tt99%05d" % (g * 1000 + i), "type": "movie", "name": "%s Film %d" % (name, i + 1), "genres": [name], "releaseInfo": "2026",
              "poster": "https://play.rifflehq.in/site/icon.png"} for g, (name, n) in enumerate(FILMS) for i in range(n)]
    chosen = [m for m in every if genre is None or genre in m["genres"]]
    return {"metas": chosen[skip:skip + 20]}

def subtitles():
    base = "http://127.0.0.1:%d/sub/" % PORT
    return {"subtitles": [{"id": "1", "lang": "eng", "url": base + "en.srt"}, {"id": "2", "lang": "eng", "url": base + "en2.vtt"},
                          {"id": "3", "lang": "mal", "url": base + "ml.srt"}, {"id": "4", "lang": "fre", "url": base + "fr.srt"},
                          {"id": "5", "lang": "ara", "url": base + "ar.srt"}, {"id": "6", "lang": "jpn", "url": base + "ja.srt"},
                          {"id": "7", "lang": "ger", "url": base + "missing.srt"}]}

LINES = {"en": ["A line of dialogue, every four seconds.", "Two lines can show at once,\nlike this."],
         "own": ["From the stream's own file.", "Still the stream's own file."],
         "ml": ["ഇത് ഒരു മലയാളം വരിയാണ്.", "നമസ്കാരം, സുഖമാണോ?"], "fr": ["Une ligne en français, déjà vu.", "Ça marche très bien."],
         "ar": ["هذا سطر باللغة العربية.", "مرحبا بالعالم"], "ja": ["これは日本語の字幕です。", "こんにちは、世界。"]}

def stamp(sec, sep):
    return "%02d:%02d:%02d%s000" % (sec // 3600, sec // 60 % 60, sec % 60, sep)

def sub_file(name):
    stem, _, ext = name.partition(".")
    lines = LINES.get(stem.rstrip("2"))
    if lines is None:
        return None
    sep = "." if ext == "vtt" else ","
    out = ["WEBVTT", ""] if ext == "vtt" else []
    for i in range(400):
        out += [str(i + 1), "%s --> %s" % (stamp(i * 4 + 1, sep), stamp(i * 4 + 4, sep)), lines[i % len(lines)], ""]
    return "\n".join(out).encode()

class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = urllib.parse.unquote(self.path.split("?")[0])
        kind = "application/json"
        if path.startswith("/sub/"):
            data, kind = sub_file(path[5:]), "text/plain; charset=utf-8"
        else:
            body = MANIFEST if path.startswith("/manifest.json") else streams(path.split("/")[-1][:-5]) if path.startswith("/stream/") else subtitles() if path.startswith("/subtitles/") else events() if path.startswith("/catalog/tv/fixture.events") else films(path[len("/catalog/movie/fixture.films"):].strip("/")[:-5] if path != "/catalog/movie/fixture.films.json" else "") if path.startswith("/catalog/movie/fixture.films") else None
            data = json.dumps(body).encode() if body else None
        self.send_response(200 if data else 404)
        data = data or b'{"err": "not found"}'
        self.send_header("content-type", kind)
        self.send_header("access-control-allow-origin", "*")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def log_message(self, *a):
        pass

http.server.HTTPServer(("0.0.0.0", PORT), H).serve_forever()
