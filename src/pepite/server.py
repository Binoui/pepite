"""Pépite over HTTP, on 127.0.0.1 only: the page, its API, and the footage it plays.

Every route is a line in ROUTES. Names in URLs are checked by the route's pattern, never unquoted, so a
request can only reach session files, thumbnails, clips and the page's own files.
"""

import errno
import hashlib
import json
import os
import re
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import unquote

from . import montage
from .desk import Desk
from .ffmpeg import Mode
from .games.wow.sync import MAX_LINE, Snapshot
from .imports import IMPORT, SyncConflict
from .store import NAME, NotFound
from .studio import ConflictError

WEB = Path(__file__).resolve().parent / "web"
TYPES = {".m3u8": "application/vnd.apple.mpegurl", ".m4s": "video/iso.segment", ".mp4": "video/mp4",
         ".js": "text/javascript", ".css": "text/css", ".html": "text/html; charset=utf-8", ".jpg": "image/jpeg"}
DAY = "max-age=86400"
MAX_BODY = 65536
MAX_LOG = 64 << 20


def local_json(fn):
    fn.local_json = True
    return fn


def _check_local(h: "Handler", expected: str) -> tuple[int, str] | None:
    for key in ("Host", "Origin", "Sec-Fetch-Site", "Content-Type", "Content-Length"):
        if len(h.headers.get_all(key, [])) > 1:
            return 400, f"duplicate {key}"
    if "Transfer-Encoding" in h.headers:
        return 400, "transfer encoding is not supported"
    port = h.server.server_port
    host = (h.headers.get("Host") or "").strip().lower()
    if host not in {f"127.0.0.1:{port}", f"localhost:{port}"}:
        return 403, "forbidden host"
    origin = h.headers.get("Origin")
    if origin is not None and origin.strip().lower() != f"http://{host}":
        return 403, "forbidden origin"
    sec_fetch = h.headers.get("Sec-Fetch-Site")
    if sec_fetch is not None and sec_fetch.strip().lower() != "same-origin":
        return 403, "forbidden cross-site request"
    ctype = (h.headers.get("Content-Type") or "").split(";", 1)[0].strip().lower()
    if ctype != expected:
        return 415, f"content-type must be {expected}"
    return None


def page(h, q):
    h.send_file(WEB / "index.html")


def asset(h, q, file):
    h.send_file(WEB / file, DAY if file == "hls.min.js" else "no-store")


def state(h, q):
    h.send_json(h.desk.state())


def games(h, q):
    h.send_json(h.desk.games())


def part(h, q):
    h.send_json(h.desk.part(q.get("name", ""), int(q.get("part", 0))))


def timeline(h, q):
    h.send_json(h.desk.timeline(q.get("name", ""), int(q.get("part", 0))))


@local_json
def find(h, req):
    h.send_json(h.desk.find(req))


def session_file(h, q, name):
    h.send_file(h.desk.session(name).path)


def playlist(h, q, name, index):
    s = h.desk.store.get(name)
    h.send_body(s.playlist(s.part(int(index))).encode(), TYPES[".m3u8"])


def piece(h, q, name, file):
    h.send_file(h.desk.store.get(name).path / file, DAY)


def thumb(h, q, name, n):
    h.send_file(h.desk.session(name).thumb(int(n)), DAY)


def clip(h, q, file):
    h.send_file(h.desk.inbox.clip(file))


def poster(h, q, file):
    h.send_file(h.desk.inbox.poster(file), DAY)


def render(h, q, project_id, file):
    h.send_file(h.desk.studio.render(project_id, file))


def split(h, req):
    h.send_json(h.desk.split())


def tag(h, req):
    h.send_json(h.desk.tag())


def _selection(req) -> tuple[str, int, float, float]:
    name, index = req["name"], req.get("part", 0)
    if not isinstance(name, str) or type(index) is not int:
        raise ValueError("Choose a recording and part.")
    start, end = req["start"], req["end"]
    if any(type(t) not in (int, float) for t in (start, end)):
        raise ValueError("Expected start and end times in seconds.")
    return name, index, start, end


def export(h, req):
    try:
        mode = Mode(req.get("mode", Mode.FAST))
    except ValueError:
        raise ValueError("Choose Exact cut or Fast copy.") from None
    label, note = req.get("label", ""), req.get("note", "")
    if not isinstance(label, str) or not isinstance(note, str):
        raise ValueError("Expected a text label and note.")
    note.encode("utf-8")
    h.send_json(h.desk.export(*_selection(req), label, note, mode))


@local_json
def export_preview(h, req):
    if req.get("mode") != Mode.FAST:
        raise ValueError("Export preview requires Fast copy.")
    h.send_json(h.desk.preview(*_selection(req)))


def keep(h, req):
    start, end = float(req["start"]), float(req["end"])
    if end - start < 0.5:
        return h.send_json({"error": "the clip is shorter than half a second"}, 400)
    h.send_json(h.desk.keep(str(req.get("name", "")), int(req.get("part", 0)), start, end))


def unkeep(h, req):
    h.send_json(h.desk.unkeep(str(req.get("name", ""))))


def import_recording(h, length):
    names = h.headers.get_all("X-Pepite-Filename", [])
    if len(names) != 1 or not names[0].isascii() or re.search(r"%(?![0-9a-fA-F]{2})", names[0]):
        raise ValueError("expected one encoded filename")
    label = unquote(names[0], errors="strict")
    recording = h.desk.imports.add(label, length, h.chunks(length))
    h.send_json({"name": recording.name})


def _read_log(h, length, expected=None):
    digest = hashlib.sha256()

    def lines(left):
        while left:
            line = h.rfile.readline(min(left, MAX_LINE + 1))
            if not line:
                raise ValueError("Incomplete log upload.")
            digest.update(line)
            yield line
            left -= len(line)
        if expected is not None and digest.hexdigest() != expected:
            raise ValueError("The log changed. Choose the file again.")

    snapshot = Snapshot.parse(lines(length))
    return digest.hexdigest(), snapshot


def log_preview(h, length, name):
    h.desk.imports.get(name)
    digest, snapshot = _read_log(h, length)
    h.send_json({"sha256": digest, "anchors": snapshot.choices()})


def log_attach(h, length, name):
    recording = h.desk.imports.get(name)

    def header(key):
        values = h.headers.get_all("X-Pepite-" + key, [])
        if len(values) != 1:
            raise ValueError(f"Expected one X-Pepite-{key} header.")
        return values[0]

    index, seconds, revision = header("Index"), header("Time"), header("Revision")
    if not re.fullmatch(r"[0-9]+", index) or not re.fullmatch(r"[0-9]+(?:\.[0-9]+)?", seconds):
        raise ValueError("Choose an event and a frame within the recording.")
    _, snapshot = _read_log(h, length, header("Sha256"))
    pair = snapshot.match(int(index), float(seconds), recording.part(0).duration)
    h.desk.imports.save_sync(name, pair, revision)
    h.send_json({"sync": pair.info()})


@local_json
def log_adjust(h, req):
    if set(req) != {"name", "revision", "video_t"}:
        raise ValueError("Expected a recording, sync revision and video time.")
    recording = h.desk.imports.get(req["name"])
    current = recording.pair
    if not current or current.revision != req["revision"]:
        raise SyncConflict("The sync changed. Reload the recording before adjusting it.")
    pair = current.snapshot.match(current.index, req["video_t"], recording.part(0).duration)
    h.desk.imports.save_sync(recording.name, pair, req["revision"])
    h.send_json({"sync": pair.info()})


@local_json
def log_detach(h, req):
    if set(req) != {"name", "revision"}:
        raise ValueError("Expected a recording and sync revision.")
    h.desk.imports.save_sync(req["name"], None, req["revision"])
    h.send_json({"sync": None})


@local_json
def remove_import(h, req):
    if set(req) != {"name"}:
        raise ValueError("expected an import name")
    name = req["name"]
    h.desk.imports.remove(name)
    h.send_json({"name": name})


@local_json
def show_in_folder(h, req):
    if set(req) != {"file"}:
        raise ValueError("Expected a clip filename.")
    h.desk.inbox.show_in_folder(req["file"])
    h.send_json({})


@local_json
def project(h, req):
    h.send_json(h.desk.studio.save(req))


@local_json
def sources(h, req):
    media = montage.sources(h.desk.inbox, req["clips"])
    h.send_json({"durations": {name: source.duration for name, source in media.items()}})


@local_json
def save_montage(h, req):
    h.send_json(h.desk.studio.save_montage(req))


@local_json
def render_montage(h, req):
    h.send_json({"file": h.desk.studio.render_montage(req["id"], req["rev"])})


@local_json
def prompt(h, req):
    h.send_json(h.desk.handoff.prepare(req))


@local_json
def handoff(h, req):
    h.send_json(h.desk.handoff.record(req))


ROUTES = [(method, re.compile(f"^{pattern}$"), handler) for method, pattern, handler in [
    ("GET", r"/", page),
    ("GET", r"/([\w.-]+\.(?:js|css))", asset),
    ("GET", r"/api/state", state),
    ("GET", r"/api/games", games),
    ("GET", r"/api/part", part),
    ("GET", r"/api/timeline", timeline),
    ("GET", rf"/s/({NAME}\.mp4|{IMPORT.pattern})", session_file),
    ("GET", rf"/s/({NAME})/part(\d+)\.m3u8", playlist),
    ("GET", rf"/s/({NAME})/(init\.mp4|seg\d+\.m4s)", piece),
    ("GET", rf"/t/({NAME}(?:\.mp4)?|{IMPORT.pattern})/(\d+)\.jpg", thumb),
    ("GET", r"/clip/([\w.-]+\.mp4)", clip),
    ("GET", r"/poster/([\w.-]+\.mp4)\.jpg", poster),
    ("GET", r"/render/([0-9a-f]{32})/([\w.-]+\.mp4)", render),
    ("POST", r"/api/split", split),
    ("POST", r"/api/tag", tag),
    ("POST", r"/api/find", find),
    ("POST", r"/api/export", export),
    ("POST", r"/api/export-preview", export_preview),
    ("POST", r"/api/keep", keep),
    ("POST", r"/api/unkeep", unkeep),
    ("POST", r"/api/import", import_recording),
    ("POST", r"/api/remove-import", remove_import),
    ("POST", rf"/api/log-preview/({IMPORT.pattern})", log_preview),
    ("POST", rf"/api/log-attach/({IMPORT.pattern})", log_attach),
    ("POST", r"/api/log-adjust", log_adjust),
    ("POST", r"/api/log-detach", log_detach),
    ("POST", r"/api/show-in-folder", show_in_folder),
    ("POST", r"/api/project", project),
    ("POST", r"/api/sources", sources),
    ("POST", r"/api/montage", save_montage),
    ("POST", r"/api/render", render_montage),
    ("POST", r"/api/prompt", prompt),
    ("POST", r"/api/handoff", handoff),
]]


class Handler(BaseHTTPRequestHandler):
    desk: Desk

    def log_message(self, *a):
        pass

    def route(self, method: str, path: str):
        for m, pattern, handler in ROUTES:
            if m == method and (match := pattern.match(path)):
                return handler, match.groups()
        return None, ()

    def do_GET(self):
        path, _, query = self.path.partition("?")
        handler, args = self.route("GET", path)
        if not handler:
            return self.send_error(404)
        try:
            handler(self, dict(x.split("=", 1) for x in query.split("&") if "=" in x), *args)
        except (NotFound, FileNotFoundError, ValueError):
            self.send_error(404)

    def do_POST(self):
        handler, args = self.route("POST", self.path)
        if not handler:
            return self.send_json({"error": "unknown endpoint"}, 404)
        guarded = getattr(handler, "local_json", False)
        upload = handler in (import_recording, log_preview, log_attach)
        if guarded or upload:
            expected = "application/octet-stream" if upload else "application/json"
            if err := _check_local(self, expected):
                return self.send_json({"error": err[1]}, err[0])
        try:
            size = self.headers.get("Content-Length", "0")
            if (guarded or upload) and not re.fullmatch(r"[0-9]+", size):
                raise ValueError("invalid Content-Length")
            length = int(size)
            if upload:
                if not length:
                    raise ValueError("expected a positive Content-Length")
                if handler in (log_preview, log_attach) and length > MAX_LOG:
                    return self.send_json({"error": "Choose a WoW combat log up to 64 MiB."}, 413)
                return handler(self, length, *args)
            if length < 0 or (guarded and length > MAX_BODY):
                return self.send_json({"error": "invalid request size"}, 413)
            data = self.rfile.read(length)
            if len(data) != length:
                raise ValueError("incomplete request")
            body = json.loads(data or b"{}")
            if not isinstance(body, dict):
                return self.send_json({"error": "expected a JSON object"}, 400)
            handler(self, body, *args)
        except (ValueError, KeyError) as e:
            self.send_json({"error": str(e)}, 400)
        except (ConflictError, SyncConflict) as e:
            self.send_json({"error": str(e)}, 409)
        except NotFound as e:
            self.send_json({"error": str(e)}, 404)
        except OSError as e:
            if upload and e.errno == errno.ENOSPC:
                return self.send_json({"error": "Not enough disk space. Free up space in the export folder."}, 507)
            self.send_json({"error": str(e)}, 500)
        except Exception as e:  # report every failure to the page
            self.send_json({"error": str(e)}, 500)

    def chunks(self, left: int):
        while left:
            chunk = self.rfile.read(min(1 << 20, left))
            if not chunk:
                raise ValueError("incomplete upload")
            yield chunk
            left -= len(chunk)

    def send_json(self, obj, code=200):
        self.send_body(json.dumps(obj).encode(), "application/json", code)

    def send_body(self, body: bytes, ctype: str, code=200):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(body)

    def send_file(self, p: Path, cache: str | None = None):
        """A file from disk, whole or the byte range asked for (the player seeks with ranges)."""
        try:
            f = p.open("rb")
        except OSError:
            return self.send_error(404)
        with f:
            size = os.fstat(f.fileno()).st_size
            start, end = 0, size - 1
            m = re.match(r"bytes=(\d*)-(\d*)", self.headers.get("Range", ""))
            if m and (m[1] or m[2]) and size:
                if m[1]:
                    start = min(int(m[1]), size - 1)
                    end = min(int(m[2]), size - 1) if m[2] else size - 1
                else:
                    start = max(0, size - int(m[2]))
                self.send_response(206)
                self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
            else:
                self.send_response(200)
            self.send_header("Content-Type", TYPES.get(p.suffix, "application/octet-stream"))
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Content-Length", str(max(0, end - start + 1)))
            self.send_header("X-Frame-Options", "DENY")
            if cache or p.suffix == ".html":
                self.send_header("Cache-Control", cache or "no-store")
            self.end_headers()
            f.seek(start)
            left = end - start + 1
            try:
                while left > 0:
                    chunk = f.read(min(1 << 20, left))
                    if not chunk:
                        break
                    self.wfile.write(chunk)
                    left -= len(chunk)
            except (BrokenPipeError, ConnectionResetError):
                pass


def make_server(desk: Desk) -> ThreadingHTTPServer:
    handler = type("Handler", (Handler,), {"desk": desk})
    return ThreadingHTTPServer(("127.0.0.1", desk.cfg.port), handler)


def serve(desk: Desk) -> None:
    with make_server(desk) as server:
        server.serve_forever()
