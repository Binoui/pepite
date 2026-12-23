import json
import os
import signal
import socket
import subprocess
import sys
import time
from contextlib import closing, contextmanager
from http.client import HTTPConnection
from pathlib import Path
from tempfile import TemporaryDirectory


@contextmanager
def running(*args, **kwargs):
    with subprocess.Popen(args, start_new_session=True, **kwargs) as process:
        try:
            yield process
        finally:
            if process.returncode is None:
                os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(process.pid, signal.SIGKILL)


def wait_for(description, check):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if result := check():
            return result
        time.sleep(0.1)
    raise TimeoutError(f"Waiting for {description}")


@contextmanager
def xvfb():
    def accepting():
        try:
            owner = int(Path(f"/tmp/.X{number}-lock").read_text())
            with socket.socket(socket.AF_UNIX) as sock:
                sock.connect(f"/tmp/.X11-unix/X{number}")
        except (OSError, ValueError):
            return False
        return owner == server.pid

    for number in range(200, 220):
        # -displayfd would skip the X lock files, take over a live desktop's :0 and delete its socket on exit.
        with running("Xvfb", f":{number}", "-screen", "0", "1440x900x24", "-nolisten", "tcp") as server:
            wait_for(f"Xvfb :{number}", lambda: server.poll() is not None or accepting())
            if server.returncode is None:
                yield f":{number}"
                return
    raise RuntimeError("Xvfb did not start on any display from :200 to :219")


def check_clip(folder, meta, start, end):
    video = folder / meta["file"]
    assert meta == json.loads(video.with_suffix(".json").read_text()), meta
    assert (meta["mode"], meta["start"], meta["end"]) == ("exact", start, end), meta
    probe = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_entries", "stream=codec_name:format=duration",
        "-of", "json", video,
    ], timeout=10))
    assert {s["codec_name"] for s in probe["streams"]} == {"h264", "aac"}, probe
    assert abs(float(probe["format"]["duration"]) - (end - start)) < 0.1, probe
    subprocess.run(["ffmpeg", "-v", "error", "-xerror", "-i", video, "-f", "null", "-"],
                   check=True, timeout=30)
    print(f"Decoded {video.name} ({end - start}s), events {meta['events']}", flush=True)


def desktop(folder):
    with xvfb() as display:
        os.environ["DISPLAY"] = display
        with running("pepite", "desktop", "--sample") as app:
            window = subprocess.check_output([
                "xdotool", "search", "--sync", "--onlyvisible", "--name", "Library$",
            ], timeout=60).splitlines()[0]
            subprocess.run(["xdotool", "windowfocus", window], check=True, timeout=5)

            def keys(*strokes):
                subprocess.run(["xdotool", "key", "--delay", "100", *strokes], check=True, timeout=5)

            def frame(previous=None):
                colors, signature = subprocess.check_output([
                    "magick", "import", "-window", window, "-crop", "440x240+250+170",
                    "-format", "%k %#", "info:",
                ], timeout=5).split()
                if int(colors) > 500 and signature != previous:
                    return signature

            keys("ctrl+2")
            wait_for("Clip", lambda: subprocess.check_output(
                ["xdotool", "getwindowname", window], timeout=5).strip().endswith(b"Clip"))
            wait_for("the first sample frame", frame)
            keys("Right", "Right", "i", "l", "o", "p")
            previous = wait_for("preview", frame)
            for _ in range(3):
                previous = wait_for("preview playback", lambda: frame(previous))
            keys("ctrl+Return")
            companion = wait_for("sample export", lambda: next(folder.glob("*.pepite.json"), None))
            sidecar = companion.with_suffix("").with_suffix(".json")
            keys("ctrl+q")
            if app.wait(timeout=15):
                raise RuntimeError("Desktop exited unsuccessfully")
    meta = json.loads(sidecar.read_text())
    check_clip(folder, meta, 2, 12)
    assert json.loads(companion.read_text())["media"]["file"] == meta["file"]
    assert [(e["who"], e["t"]) for e in meta["events"]] == [("Ember", 6), ("Frost", 8)], meta


def web(inbox):
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]

    def request(path, data=None, **headers):
        if isinstance(data, dict):
            data = json.dumps(data).encode()
            headers["Content-Type"] = "application/json"
        elif data is not None:
            headers["Content-Type"] = "application/octet-stream"
        with closing(HTTPConnection("127.0.0.1", port, timeout=30)) as conn:
            conn.request("GET" if data is None else "POST", path, data, headers)
            with conn.getresponse() as response:
                body = response.read()
                assert response.status == 200, (path, response.status, body[:500])
                return json.loads(body) if path.startswith("/api/") else body

    def ready():
        try:
            return request("/api/state")
        except ConnectionRefusedError:
            return None

    with running("pepite", "serve", env=dict(os.environ, PEPITE_PORT=str(port))):
        state = wait_for("pepite serve", ready)
        assert state["inbox"] == str(inbox), state
        page = request("/")
        for asset in ("/main.js", "/hls.min.js", "/style.css", "/workspace.css"):
            assert asset.encode() in page and request(asset), asset

        source = inbox.parent / "raid.mp4"
        subprocess.run([
            "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=24:d=5",
            "-f", "lavfi", "-i", "sine=duration=5", "-c:v", "libx264", "-c:a", "aac", source,
        ], check=True, timeout=30)
        name = request("/api/import", source.read_bytes(), **{"X-Pepite-Filename": source.name})["name"]
        cut = dict(name=name, start=1.25, end=3.25, mode="exact")
        plain = request("/api/export", cut)
        check_clip(inbox, plain, 1.25, 3.25)
        assert plain["events"] == [], plain

        log = (b'06/14/2025 20:00:08.0000  PARTY_KILL,Player-1-00000001,"Nova",0x511,0x0,'
               b'Player-2-00000002,"Ash",0x548,0x0,0\n')
        preview = request(f"/api/log-preview/{name}", log)
        [anchor] = preview["anchors"]
        request(f"/api/log-attach/{name}", log, **{
            "X-Pepite-Sha256": preview["sha256"], "X-Pepite-Index": str(anchor["index"]),
            "X-Pepite-Time": "2", "X-Pepite-Revision": "none",
        })
        paired = request("/api/export", cut)
        check_clip(inbox, paired, 1.25, 3.25)
        assert paired["events"] == [{"kind": "kill", "who": "Ash", "t": 0.75}], paired


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run this smoke test with Python assertions enabled")
    signal.signal(signal.SIGTERM, lambda sig, frame: sys.exit(128 + sig))
    with TemporaryDirectory() as home:
        os.chdir(home)
        inbox = Path(home) / "inbox"
        path = os.environ["PATH"]
        os.environ.clear()
        os.environ.update(PATH=path, HOME=home, TMPDIR=home, XDG_RUNTIME_DIR=home, XDG_SESSION_TYPE="x11",
                          LIBGL_ALWAYS_SOFTWARE="1", VK_LOADER_DRIVERS_SELECT="lvp*",
                          PULSE_SERVER="unix:/dev/null", ALSOFT_DRIVERS="null",
                          PEPITE_DIR=f"{home}/sessions", PEPITE_INBOX=str(inbox))
        web(inbox)
        desktop(inbox / "sample")
