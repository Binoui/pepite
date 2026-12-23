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

            window = subprocess.check_output(["xdotool", "search", "--sync", "--onlyvisible", "--name", "Library$"],
                                             env=env, timeout=20).splitlines()[0].decode()
            subprocess.run(["xdotool", "windowfocus", window], env=env, check=True)

            def frame():
                data = subprocess.check_output(["magick", "import", "-window", window, "-crop", "440x240+250+170",
                                                "-format", "%k %#", "info:"], env=env, timeout=5)
                count, signature = data.split()
                return signature if int(count) > 500 else None

            def pixel(x=450, y=250):
                rgb = subprocess.check_output(["magick", "import", "-window", window, "-crop", f"1x1+{x}+{y}",
                                               "-depth", "8", "rgb:-"], env=env, timeout=5)
                return dominant(rgb)

            def showing(tab):
                title = subprocess.check_output(["xdotool", "getwindowname", window], env=env, timeout=5)
                return title.strip().endswith(tab.encode())

            if video:
                keys("ctrl+2")
                wait_until(lambda: showing("Clip"))
                wait_for_frame(frame)
            yield keys, frame if video else pixel, mouse, showing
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
    with clipper(desk, tmp_path) as (keys, frame, _, _):
        keys("l", "l", "l")
        time.sleep(0.5)
        edge = frame()
        keys("j")
        wait_for_frame(frame, edge)


def test_keep_and_reopen_a_named_cut(desk, media, tmp_path):
    source = use_media(media, desk.root)
    with clipper(desk, tmp_path) as (keys, frame, mouse, showing):
        keys("Right", "Right", "i", "l", "o", "ctrl+q", "Escape")
        assert showing("Clip")
        mouse(1054, 84, "click", "1")
        wait_until(lambda: list(desk.root.glob("*/keep")))
        mouse(745, 768, "click", "1")
        keys("w", "i", "n", "Return", "ctrl+Return")
        wait_until(lambda: list(desk.inbox.glob("*_win-*.json")))
        keys("ctrl+z", "ctrl+1")
        wait_until(lambda: showing("Library"))
        wait_for_frame(frame)
        mouse(202, 677, "click", "1")
        wait_until(lambda: showing("Clip"))
        mouse(745, 768, "click", "1")
        keys("ctrl+a", "a", "l", "t", "Return", "ctrl+Return")
        wait_until(lambda: list(desk.inbox.glob("*_alt-*.json")))
    clips = [json.loads(sidecar.read_text()) for sidecar in inbox_metadata(desk)]
    assert {clip["note"] for clip in clips} == {"win", "alt"}
    for clip in clips:
        assert clip["session"] == source.name
        assert (clip["start"], clip["end"]) == pytest.approx((2, 12), abs=0.1)


def test_zoom_and_scrub_outside_timeline(desk, media, tmp_path):
    use_media(media, desk.root)
    with clipper(desk, tmp_path) as (keys, _, mouse, _):
        mouse(620, 706, "click", "4")
        mouse(280, 706, "mousedown", "1")
        mouse(620, 600, "mouseup", "1")
        keys("i")
        mouse(1195, 706, "click", "1")
        keys("o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert meta["start"] == pytest.approx(12, abs=0.1)
    assert 12.5 < meta["end"] < 23


def test_game_overview_keeps_full_part_when_trimming(desk, media, tmp_path):
    use_media(media, desk.root)
    CombatLog(desk.logs, T0 - 5).kill(T0 + 18, foe("Vexen")).taken(T0 + 8, 3200).write()
    with clipper(desk, tmp_path) as (keys, _, mouse, _):
        keys("Right", "Right", "i")
        mouse(41, 706, "click", "--repeat", "6", "4")
        mouse(924, 577, "click", "1")
        keys("o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert meta["start"] == pytest.approx(2, abs=0.1)
    assert 12 <= meta["end"] < 14


def test_pan_from_a_game_marker_keeps_playback_and_moves_the_seek_target(desk, media, tmp_path):
    use_media(media, desk.root)
    CombatLog(desk.logs, T0 - 5).kill(T0 + 12, foe("Vexen")).taken(T0 + 8, 3200).write()
    with clipper(desk, tmp_path) as (keys, _, mouse, _):
        keys("Right", "Right")
        mouse(656, 600, "click", "--repeat", "8", "4")
        mouse(656, 577, "mousedown", "1")
        mouse(120, 470, "mouseup", "1")
        keys("i")
        mouse(656, 600, "click", "1")
        keys("o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert (meta["start"], meta["end"]) == pytest.approx((2, 14.5), abs=0.1)


def test_zoom_keeps_a_marker_under_the_pointer_and_show_all_restores_the_scale(desk, media, tmp_path):
    use_media(media, desk.root)
    CombatLog(desk.logs, T0 - 5).kill(T0 + 18, foe("Vexen")).taken(T0 + 8, 3200).write()
    with clipper(desk, tmp_path) as (keys, _, mouse, _):
        mouse(919, 577, "click", "--repeat", "8", "4")
        mouse(919, 577, "click", "1")
        keys("space", "i")
        mouse(224, 552, "click", "1")
        mouse(1013, 600, "click", "1")
        keys("o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert 12 <= meta["start"] < 14
    assert meta["end"] == pytest.approx(20, abs=0.1)


def test_browsing_moments_preserves_the_zoomed_cut(desk, media, tmp_path):
    use_media(media, desk.root)
    CombatLog(desk.logs, T0 - 5).taken(T0 + 6, 3200).kill(T0 + 20, foe("Vexen")).write()
    with clipper(desk, tmp_path) as (keys, _, mouse, _):
        mouse(388, 604, "click", "1")
        keys("i", "Right", "Right", "o")
        mouse(375, 706, "click", "--repeat", "8", "4")
        keys("n")
        mouse(375, 706, "click", "1")
        keys("o", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert (meta["start"], meta["end"]) == pytest.approx((6, 7), abs=0.1)


def test_clip_from_second_part(desk, media, tmp_path):
    use_media(media, desk.root, splits=(1,))
    CombatLog(desk.logs, T0 - 5).kill(T0 + 10, foe("Vexen")).write()
    with clipper(desk, tmp_path) as (keys, frame, _, _):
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


def test_clip_restores_marks_and_undo_after_changing_parts(desk, media, tmp_path):
    use_media(media, desk.root, splits=(1,))
    with clipper(desk, tmp_path) as (keys, frame, mouse, _):
        keys("Right", "Right", "i", "l", "o", "Right", "o")
        previous = wait_for_frame(frame)
        keys("ctrl+1")
        mouse(1161, 94, "click", "1")
        mouse(300, 274, "click", "1")
        wait_for_frame(frame, previous)
        keys("Right", "i", "ctrl+1")
        mouse(300, 175, "click", "1")
        wait_for_frame(frame)
        keys("ctrl+z", "ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert meta["part"] == 1
    assert (meta["start"], meta["end"]) == pytest.approx((2, 12), abs=0.1)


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

    with clipper(desk, tmp_path) as (keys, _, _, _):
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


def saved_plays(desk):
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
    return names


def test_native_montage(desk, tmp_path):
    blue, green, red = saved_plays(desk)

    with clipper(desk, tmp_path, video=False) as (keys, pixel, mouse, showing):
        def green_library_poster():
            return pixel(x=879) == "green"

        wait_until(green_library_poster)
        wait_until(lambda: pixel(390) == "blue")
        keys("Down", "a", "Up", "a", "Down", "Down", "a", "Up")
        wait_until(lambda: pixel(390) == "green")
        keys("ctrl+q", "Escape")
        mouse(110, 690, "mousedown", "1", "sleep", "0.1")
        mouse(154, 690, "sleep", "0.1")
        mouse(470, 690, "sleep", "0.1")
        mouse(488, 690, "mouseup", "1")
        keys("Return")
        wait_until(lambda: showing("Studio") and pixel(450) == "blue")
        keys("alt+Right", "Right", "i", "Escape")
        studio = desk.inbox / "studio"
        wait_until(lambda: list(studio.glob("*/project.json")))
        [project] = studio.glob("*/project.json")
        saved = json.loads(project.read_text())
        cuts = saved["sequence"]
        assert [cut["file"] for cut in cuts] == [red, blue, green]
        assert cuts[1]["start"] == pytest.approx(1, abs=0.1)
        wait_until(green_library_poster)
        keys("ctrl+o")
        wait_until(lambda: showing("Studio") and pixel() == "red")
        keys("space")
        wait_until(lambda: pixel(450) == "blue")
        wait_until(lambda: pixel() == "green")
        keys("ctrl+Return")
        wait_until(lambda: list((project.parent / "renders").glob("*.mp4")))
        [video] = (project.parent / "renders").glob("*.mp4")
    duration = subprocess.check_output(["ffprobe", "-v", "error", "-show_entries", "format=duration",
                                       "-of", "csv=p=0", str(video)])
    assert float(duration) == pytest.approx(5, abs=0.12)
    for t, color in [(1, "red"), (2.5, "blue"), (3.5, "green")]:
        rgb = subprocess.check_output(["ffmpeg", "-v", "error", "-ss", str(t), "-i", str(video),
                                       "-vf", "scale=1:1", "-frames:v", "1", "-pix_fmt", "rgb24",
                                       "-f", "rawvideo", "-"])
        assert dominant(rgb) == color


def test_append_to_active_and_saved_montage(desk, tmp_path):
    blue, green, red = saved_plays(desk)
    with clipper(desk, tmp_path, video=False) as (keys, pixel, mouse, showing):
        wait_until(lambda: pixel() == "blue")
        keys("a", "Down", "Return")
        wait_until(lambda: pixel() == "blue" and showing("Studio"))
        keys("Right", "i", "ctrl+1", "ctrl+q")
        wait_until(lambda: showing("Studio") and pixel() == "blue")
        mouse(1161, 605, "click", "1")
        wait_until(lambda: pixel() == "green")
        keys("a", "Return")
        wait_until(lambda: showing("Studio") and pixel() == "green")
        keys("ctrl+z")
        wait_until(lambda: pixel() == "blue")
        keys("ctrl+y")
        wait_until(lambda: pixel() == "green")
        mouse(1060, 141, "click", "1")
        keys("t", "i", "g", "h", "t", "Escape", "Escape")
        studio = desk.inbox / "studio"
        wait_until(lambda: list(studio.glob("*/project.json")))
        [project] = studio.glob("*/project.json")
        original = json.loads(project.read_text())
        assert original["brief"] == "tight"
        assert [c["file"] for c in original["sequence"]] == [blue, green]
        assert original["sequence"][0]["start"] == pytest.approx(1, abs=0.1)
        wait_until(lambda: showing("Library"))
        keys("ctrl+f", "r", "e", "d", "Return")
        wait_until(lambda: pixel() == "red")
        keys("a")
        mouse(978, 616, "click", "1")
        mouse(1110, 170, "click", "1")
        wait_until(lambda: showing("Studio") and pixel() == "red")
        keys("ctrl+s")
        wait_until(lambda: json.loads(project.read_text())["rev"] == original["rev"] + 1)
        updated = json.loads(project.read_text())
        assert updated["brief"] == original["brief"]
        assert updated["sequence"][:-1] == original["sequence"]
        assert updated["sequence"][-1]["file"] == red


def test_native_finder_opens_editable_cut_and_exports(desk, media, tmp_path):
    use_media(media, desk.root)
    (CombatLog(desk.logs, T0 - 5)
     .zone(T0, 529, "Arathi Basin")
     .kill(T0 + 10, foe("Vexen"))
     .kill(T0 + 14, foe("Kaelen"))
     .write())
    with clipper(desk, tmp_path, video=False) as (keys, _, _, showing):
        keys("ctrl+shift+f", "a", "r", "a", "t", "h", "i", "Tab", "k", "a", "e", "l", "e", "n", "Return")
        time.sleep(0.8)
        keys("Return")
        wait_until(lambda: showing("Clip"))
        time.sleep(0.8)
        keys("ctrl+Return")
        wait_until(lambda: inbox_metadata(desk))
    [sidecar] = inbox_metadata(desk)
    meta = json.loads(sidecar.read_text())
    assert [e["who"] for e in meta["events"]] == ["Vexen", "Kaelen"]
    assert meta["start"] == pytest.approx(0, abs=0.1)
    assert meta["end"] == pytest.approx(19, abs=0.1)


def test_native_studio_opens_short_project_and_saves_revision(desk, tmp_path):
    blue, _, _ = saved_plays(desk)
    desk.start()
    created = desk.request("/api/project", {
        "title": "Short test",
        "format": "short",
        "brief": "Cut tight.",
        "clips": [blue],
    }, {"Content-Type": "application/json"})
    assert created.status == 200
    project_id = created.json()["id"]
    desk.stop()

    with clipper(desk, tmp_path, video=False) as (keys, pixel, _, showing):
        wait_until(lambda: pixel(390) == "blue")
        keys("ctrl+o")
        wait_until(lambda: showing("Studio") and pixel(450) == "blue")
        keys("Right", "i", "ctrl+s")
        project_path = desk.inbox / "studio" / project_id / "project.json"
        wait_until(lambda: json.loads(project_path.read_text())["rev"] == 2)
    saved = json.loads(project_path.read_text())
    assert saved["format"] == "short"
    assert saved["brief"] == "Cut tight."
    assert saved["sequence"][0]["start"] == pytest.approx(1, abs=0.1)
