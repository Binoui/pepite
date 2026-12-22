import json
import os
import subprocess
import time
from contextlib import contextmanager
from pathlib import Path

import pytest

from conftest import T0, CombatLog, foe, needs_ffmpeg, upload, use_media
from smoke import xvfb

BINARY = os.environ.get("PEPITE_DESKTOP")
pytestmark = [needs_ffmpeg, pytest.mark.skipif(not BINARY, reason="set PEPITE_DESKTOP to test the native Clipper")]


def inbox_metadata(desk):
    return [p for p in desk.inbox.glob("*.json") if not p.name.endswith(".pepite.json")]


@contextmanager
def clipper(desk, tmp_path, *, video=True):
    desk.start()
    with xvfb() as display:
        runtime = tmp_path / "runtime"
        runtime.mkdir(mode=0o700)
        env = dict(desk.env(), DISPLAY=display, XDG_SESSION_TYPE="x11", XDG_RUNTIME_DIR=str(runtime),
                   HOME=str(tmp_path), PULSE_SERVER="unix:/dev/null", ALSOFT_DRIVERS="null")
        for key in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS"):
            env.pop(key, None)
        app = subprocess.Popen([str(Path(BINARY).resolve())], env=env)
        try:
            def keys(*strokes):
                subprocess.run(["xdotool", "key", "--delay", "100", *strokes], env=env, check=True)

            def mouse(x, y, *actions):
                subprocess.run(["xdotool", "mousemove", "--window", window, str(x), str(y), *actions],
                               env=env, check=True)

            window = subprocess.check_output(["xdotool", "search", "--sync", "--onlyvisible", "--name", "Clipper"],
                                             env=env, timeout=20).splitlines()[0].decode()
            subprocess.run(["xdotool", "windowfocus", window], env=env, check=True)

            def frame():
                data = subprocess.check_output(["magick", "import", "-window", window, "-crop", "480x270+550+160",
                                                "-format", "%k %#", "info:"], env=env, timeout=5)
                count, signature = data.split()
                return signature if int(count) > 500 else None

            def pixel(x=730):
                rgb = subprocess.check_output(["magick", "import", "-window", window, "-crop", f"1x1+{x}+250",
                                               "-depth", "8", "rgb:-"], env=env, timeout=5)
                return dominant(rgb)

            if video:
                wait_for_frame(frame)
            yield keys, frame if video else pixel, mouse
        finally:
            app.terminate()
            app.wait(timeout=5)


def wait_for_frame(frame, previous=None):
    for _ in range(100):
        current = frame()
        if current and current != previous:
            return current
        time.sleep(0.1)
    pytest.fail("No new video frame appeared in the native window")


def test_seek_back_from_a_live_edge_without_waiting_for_new_footage(desk, media, tmp_path):
    session = use_media(media, desk.root)
    playlist = session / "index.m3u8"
    playlist.write_text(playlist.read_text().replace("#EXT-X-ENDLIST", ""))
    (desk.root / ".live").write_text(session.name)
    with clipper(desk, tmp_path) as (keys, frame, _):
        keys("l", "l", "l")
        time.sleep(0.5)
        edge = frame()
        keys("j")
        wait_for_frame(frame, edge)


def test_zoom_and_scrub_outside_timeline(desk, media, tmp_path):
    use_media(media, desk.root)
    with clipper(desk, tmp_path) as (keys, _, mouse):
        mouse(764, 716, "click", "4")
        mouse(500, 716, "mousedown", "1")
        mouse(764, 600, "mouseup", "1")
        keys("i")
        mouse(1210, 716, "click", "1")
        keys("o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert meta["start"] == pytest.approx(12, abs=0.1)
    assert 12.5 < meta["end"] < 23


def test_game_overview_keeps_full_part_when_trimming(desk, media, tmp_path):
    use_media(media, desk.root)
    CombatLog(desk.logs, T0 - 5).kill(T0 + 18, foe("Vexen")).taken(T0 + 8, 3200).write()
    with clipper(desk, tmp_path) as (keys, _, mouse):
        keys("Right", "Right", "i")
        mouse(315, 716, "click", "--repeat", "6", "4")
        mouse(1010, 573, "click", "1")
        keys("o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert meta["start"] == pytest.approx(2, abs=0.1)
    assert 12 <= meta["end"] < 14


def test_pan_from_a_game_marker_keeps_playback_and_moves_the_seek_target(desk, media, tmp_path):
    use_media(media, desk.root)
    CombatLog(desk.logs, T0 - 5).kill(T0 + 12, foe("Vexen")).taken(T0 + 8, 3200).write()
    with clipper(desk, tmp_path) as (keys, _, mouse):
        keys("Right", "Right")
        mouse(800, 600, "click", "--repeat", "8", "4")
        mouse(800, 573, "mousedown", "1")
        mouse(380, 470, "mouseup", "1")
        keys("i")
        mouse(800, 600, "click", "1")
        keys("o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert (meta["start"], meta["end"]) == pytest.approx((2, 14.5), abs=0.1)


def test_zoom_keeps_a_marker_under_the_pointer_and_show_all_restores_the_scale(desk, media, tmp_path):
    use_media(media, desk.root)
    CombatLog(desk.logs, T0 - 5).kill(T0 + 18, foe("Vexen")).taken(T0 + 8, 3200).write()
    with clipper(desk, tmp_path) as (keys, _, mouse):
        mouse(1005, 573, "click", "--repeat", "8", "4")
        mouse(1005, 573, "click", "1")
        keys("space", "i")
        mouse(481, 548, "click", "1")
        mouse(1080, 600, "click", "1")
        keys("o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert 12 <= meta["start"] < 14
    assert meta["end"] == pytest.approx(20, abs=0.1)


def test_browsing_moments_preserves_the_zoomed_cut(desk, media, tmp_path):
    use_media(media, desk.root)
    CombatLog(desk.logs, T0 - 5).taken(T0 + 6, 3200).kill(T0 + 20, foe("Vexen")).write()
    with clipper(desk, tmp_path) as (keys, _, mouse):
        mouse(590, 604, "click", "1")
        keys("i", "Right", "Right", "o")
        mouse(574, 716, "click", "--repeat", "8", "4")
        keys("n")
        mouse(574, 716, "click", "1")
        keys("o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert (meta["start"], meta["end"]) == pytest.approx((6, 7), abs=0.1)


def test_clip_from_second_part(desk, media, tmp_path):
    use_media(media, desk.root, splits=(1,))
    CombatLog(desk.logs, T0 - 5).kill(T0 + 10, foe("Vexen")).write()
    with clipper(desk, tmp_path) as (keys, frame, _):
        keys("Right", "Right", "i", "l", "o")
        keys("p")
        first = wait_for_frame(frame)
        wait_for_frame(frame, first)
        keys("space", "ctrl+Return")
        for _ in range(100):
            if inbox_metadata(desk):
                break
            time.sleep(0.1)
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert meta["mode"] == "exact"
    assert meta["part"] == 1
    assert meta["start"] == pytest.approx(2, abs=0.1)
    assert meta["end"] == pytest.approx(12, abs=0.1)
    assert meta["session_time"] == pytest.approx(8, abs=0.1)
    [event] = meta["events"]
    assert event["who"] == "Vexen"
    clip = sidecar.with_suffix(".mp4")
    probe = json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-show_entries",
                       "stream=codec_type:format=duration", "-of", "json", str(clip)]))
    assert {s["codec_type"] for s in probe["streams"]} == {"video", "audio"}
    duration = float(probe["format"]["duration"])
    assert 9.9 <= duration <= 11.1
    assert event["t"] == pytest.approx(duration - 8, abs=0.15)
    assert desk.get("/api/state").json()["clips"][0]["file"] == clip.name


@pytest.mark.parametrize("paired, mode", [(False, "exact"), (True, "exact"), (True, "fast")])
def test_clip_from_import_after_restart(desk, media, tmp_path, paired, mode):
    desk.start()
    name = upload(desk, "import", (media / "old.mp4").read_bytes(),
                  **{"X-Pepite-Filename": "Raid%20night.mp4"}).json()["name"]
    if paired:
        log = (Path(__file__).parent / "fixtures" / "wow-v22.txt").read_bytes()
        preview = upload(desk, f"log-preview/{name}", log).json()
        ash = next(event for event in preview["anchors"] if "Ash" in event["text"])
        attached = upload(desk, f"log-attach/{name}", log, **{
            "X-Pepite-Sha256": preview["sha256"], "X-Pepite-Index": str(ash["index"]),
            "X-Pepite-Time": "2.5", "X-Pepite-Revision": "none",
        })
        assert attached.status == 200, attached.body
    desk.stop()

    with clipper(desk, tmp_path) as (keys, _, _):
        if mode == "fast":
            keys("f")
        keys("Right", "Right", "i", "l", "o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert meta["mode"] == mode
    assert meta["session"] == name
    assert (meta["start"], meta["end"]) == pytest.approx((2, 12), abs=0.1)
    gameplay = sidecar.with_suffix(".pepite.json")
    assert gameplay.is_file() == paired
    if paired:
        assert [e["target"] for e in json.loads(gameplay.read_text())["events"]
                if e["type"] == "killing_blow"] == ["Ash", "Ember"]
        first, second = meta["events"]
        assert (first["who"], second["who"]) == ("Ash", "Ember")
        assert second["multi"] == 2
        duration = float(subprocess.check_output([
            "ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0",
            str(sidecar.with_suffix(".mp4")),
        ]))
        assert (first["t"], second["t"]) == pytest.approx((duration - 9.5, duration - 3.5), abs=0.15)
    else:
        assert meta["events"] == []
    assert sidecar.with_suffix(".mp4").stat().st_size > 0


def dominant(rgb):
    return ("red", "green", "blue")[rgb.index(max(rgb))] if max(rgb) - min(rgb) > 80 else None


def wait_until(predicate):
    for _ in range(100):
        if predicate():
            return
        time.sleep(0.08)
    pytest.fail("Native editor did not reach the expected state")


def test_native_montage(desk, tmp_path):
    desk.inbox.mkdir()
    names = []
    for i, color in enumerate(("red", "green", "blue")):
        name = f"play-{color}.mp4"
        names.insert(0, name)
        clip = desk.inbox / name
        audio = [] if color == "blue" else ["-f", "lavfi", "-i", "sine=duration=2"]
        subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"color={color}:s=320x180:r=30:d=2",
                        *audio, "-c:v", "libx264", "-c:a", "aac", str(clip)],
                       check=True)
        meta = dict(file=name, session="2026-11-20_20-00-00", part=0, start=0, end=1.7, events=[])
        sidecar = clip.with_suffix(".json")
        sidecar.write_text(json.dumps(meta))
        os.utime(sidecar, (T0 + i, T0 + i))

    with clipper(desk, tmp_path, video=False) as (keys, pixel, _):
        def green_library_poster():
            return pixel(x=110) == "green"

        keys("ctrl+2")
        wait_until(green_library_poster)
        keys("ctrl+a", "Return")
        wait_until(lambda: pixel() == "blue")
        keys("alt+Right", "Right", "i", "Escape")
        studio = desk.inbox / "studio"
        wait_until(lambda: list(studio.glob("*/project.json")))
        [project] = studio.glob("*/project.json")
        saved = json.loads(project.read_text())
        cuts = saved["sequence"]
        assert [cut["file"] for cut in cuts] == [names[1], names[0], names[2]]
        assert cuts[1]["start"] == pytest.approx(1, abs=0.1)
        wait_until(green_library_poster)
        keys("ctrl+o")
        wait_until(lambda: pixel() == "green")
        keys("space")
        wait_until(lambda: pixel() == "blue")
        wait_until(lambda: pixel() == "red")
        keys("ctrl+Return")
        wait_until(lambda: list((project.parent / "renders").glob("*.mp4")))
        [video] = (project.parent / "renders").glob("*.mp4")
    duration = subprocess.check_output(["ffprobe", "-v", "error", "-show_entries", "format=duration",
                                       "-of", "csv=p=0", str(video)])
    assert float(duration) == pytest.approx(5, abs=0.12)
    for t, color in [(1, "green"), (2.5, "blue"), (3.5, "red")]:
        rgb = subprocess.check_output(["ffmpeg", "-v", "error", "-ss", str(t), "-i", str(video),
                                       "-vf", "scale=1:1", "-frames:v", "1", "-pix_fmt", "rgb24",
                                       "-f", "rawvideo", "-"])
        assert dominant(rgb) == color
