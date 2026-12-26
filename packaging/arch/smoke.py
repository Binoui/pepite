import json
import os
import signal
import socket
import subprocess
import sys
import time
from contextlib import contextmanager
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


def wait_for(description, check, *, interval=0.1):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if result := check():
            return result
        time.sleep(interval)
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
        # Other workers may already be using the low numbers. The lock can
        # race, so still verify the PID and socket after starting our server.
        if Path(f"/tmp/.X{number}-lock").exists():
            continue
        # -displayfd would skip the X lock files, take over a live desktop's :0 and delete its socket on exit.
        with running("Xvfb", f":{number}", "-screen", "0", "1440x900x24", "-nolisten", "tcp") as server:
            wait_for(f"Xvfb :{number}", lambda: server.poll() is not None or accepting(), interval=0.01)
            if server.returncode is None:
                yield f":{number}"
                return
    raise RuntimeError("Xvfb did not start on any display from :200 to :219")


def check_clip(folder, meta, start, end, *, audio=True):
    video = folder / meta["file"]
    assert meta == json.loads(video.with_suffix(".json").read_text()), meta
    assert (meta["mode"], meta["start"], meta["end"]) == ("exact", start, end), meta
    probe = json.loads(subprocess.check_output([
        "ffprobe", "-v", "error", "-show_entries", "stream=codec_name:format=duration",
        "-of", "json", video,
    ], timeout=10))
    expected = ["aac", "h264"] if audio else ["h264"]
    assert sorted(s["codec_name"] for s in probe["streams"]) == expected, probe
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


def first_launch(editor):
    with TemporaryDirectory() as home, xvfb() as display:
        root = Path(home)
        sessions = root / "sessions"
        inbox = root / "Videos/pepite"
        # Catch unexpected attempts to start capture without ever reaching a real user service.
        for tool in ("systemctl", "systemd-run", "gpu-screen-recorder"):
            stub = root / tool
            stub.write_text('#!/bin/sh\necho "$0" >> "$HOME/unexpected-start"\nexit 1\n')
            stub.chmod(0o755)
        env = dict(PATH=f'{home}:{os.environ["PATH"]}', HOME=home, TMPDIR=home, DISPLAY=display,
                   XDG_RUNTIME_DIR=home, XDG_SESSION_TYPE="x11", LIBGL_ALWAYS_SOFTWARE="1",
                   PULSE_SERVER="unix:/dev/null", ALSOFT_DRIVERS="null", PEPITE_PORT="obsolete",
                   PEPITE_DIR=str(sessions), PEPITE_WOW=str(root / "wow"))

        def tool(*args, timeout=10):
            return subprocess.check_output(args, env=env, timeout=timeout).strip()

        def focus(title):
            wid = tool("xdotool", "search", "--sync", "--onlyvisible", "--name", title, timeout=30)
            window = wid.splitlines()[0].decode()
            tool("xdotool", "windowfocus", window)
            return window

        def keys(*strokes):
            tool("xdotool", "key", "--delay", "100", *strokes)

        with running(editor, env=env) as app:
            library = focus("Library$")

            def welcome():
                # The gold Open recording icon distinguishes the chooser from the setup guide.
                return float(tool("magick", "import", "-window", library, "-crop", "50x100+320+345",
                                  "-format", "%[fx:mean.r-mean.b]", "info:")) > 0.1

            wait_for("the first launch choices", welcome)
            tool("xdotool", "mousemove", "--window", library, "520", "570", "click", "1")
            wait_for("recording setup", lambda: not welcome())
            keys("Escape")
            wait_for("back to Library", welcome)
            assert not sessions.exists() and not inbox.exists()
            tool("xdotool", "mousemove", "--window", library, "520", "485", "click", "1")
            sample = focus("Clip$")
            assert b"Sample" in tool("xdotool", "getwindowname", sample)
            assert len(list(root.glob("pepite-sample-*"))) == 1
            wait_for("sample video", lambda: int(tool(
                "magick", "import", "-window", sample, "-crop", "440x240+250+170",
                "-format", "%k", "info:",
            )) > 500)
            keys("ctrl+Return")
            folder = inbox / "sample"
            companion = wait_for("sample export", lambda: next(folder.glob("*.pepite.json"), None))
            meta = json.loads(companion.with_suffix("").with_suffix(".json").read_text())
            check_clip(folder, meta, 2, 12)
            assert [(e["who"], e["t"]) for e in meta["events"]] == [("Ember", 6), ("Frost", 8)]
            keys("ctrl+w")
            wait_for("sample cleanup", lambda: not list(root.glob("pepite-sample-*")))
            assert focus("Library$") == library
            keys("ctrl+q")
            assert app.wait(timeout=10) == 0
        assert not (root / "unexpected-start").exists()
        assert not sessions.exists() and not (root / "wow").exists()
        assert list(inbox.iterdir()) == [folder] and companion.is_file()


def cli_smoke(home):
    ver = subprocess.check_output(["pepite", "--version"], text=True, timeout=10)
    assert ver.startswith("pepite "), ver

    cs2 = home / "cs2"
    (cs2 / "game" / "csgo" / "cfg").mkdir(parents=True)
    out = subprocess.check_output(
        ["pepite", "setup", "cs2"],
        env=dict(os.environ, PEPITE_CS2=str(cs2)),
        text=True,
        timeout=10,
    ).strip()
    assert Path(out).is_file(), out
    assert (home / ".config" / "pepite" / "cs2.token").is_file()
    print(f"CLI smoke passed: {ver.strip()}, CS2 config at {out}", flush=True)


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
        cli_smoke(Path(home))
        launcher = Path("/usr/share/applications/pepite-desktop.desktop").read_text().splitlines()
        assert "Exec=pepite-desktop" in launcher and "Icon=pepite-desktop" in launcher
        assert Path("/usr/share/icons/hicolor/scalable/apps/pepite-desktop.svg").is_file()
        first_launch("pepite-desktop")
        desktop(inbox / "sample")
