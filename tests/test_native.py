#!/usr/bin/env python3
"""End-to-end Xvfb window tests for the native GPUI pepite-desktop binary (Python stdlib only)."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
import uuid
import zlib
from contextlib import contextmanager
from datetime import datetime, timezone
from pathlib import Path
from unittest.mock import patch

REPO = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO / "packaging" / "arch"))
from smoke import check_clip, running, wait_for, xvfb  # noqa: E402

INSTALLED = "/usr/bin/pepite-desktop"
BINARY = os.environ.get("PEPITE_DESKTOP")
needs_picker = unittest.skipUnless(
    shutil.which("dbus-run-session") and Path("/usr/share/xdg-desktop-portal/portals/gtk.portal").exists(),
    "the native file picker needs dbus-run-session and xdg-desktop-portal-gtk",
)

START = datetime(2026, 11, 20, 20, 0, 0).timestamp()
SKEW = 0.4
T0 = START + SKEW

ME = ("Player-1-0000000A", "Me-Realm-PvP-EU", 0x511)
MOB = ("Creature-0-7090-1-102618-5244-00008E9055", "Zukk'ash Stinger", 0x10A48)
ADVANCED = "0000000000000000,3090,3119,188,0,2798,0,0,0,1,0,0,0,-5371.71,80.41,1444,6.1903,46"

MEDIA_COMMAND = [
    "ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
    "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30",
    "-f", "lavfi", "-i", "sine=frequency=440",
    "-c:v", "libx264", "-preset", "ultrafast", "-g", "30", "-keyint_min", "30", "-sc_threshold", "0",
    "-pix_fmt", "yuv420p", "-c:a", "aac",
]


def unit(who):
    guid, name, flags = who
    return f'{guid},"{name}",{flags:#x},0x80000000'


def foe(name: str):
    return (f"Player-2-{zlib.crc32(name.encode()):08X}", f"{name}-Other-PvP-EU", 0x548)


def session_name(start: float) -> str:
    return datetime.fromtimestamp(start).strftime("%Y-%m-%d_%H-%M-%S")


class CombatLog:
    def __init__(self, logs: Path, opened: float):
        self.path = logs / f"WoWCombatLog-{datetime.fromtimestamp(opened):%m%d%y_%H%M%S}.txt"
        self.lines: list[tuple[float, str]] = []
        self.add(opened, "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,1.60.1,PROJECT_ID,18")

    def add(self, at: float, body: str) -> CombatLog:
        self.lines.append((at, body))
        return self

    def zone(self, at, instance, name):
        return self.add(at, f'ZONE_CHANGE,{instance},"{name}",0')

    def taken(self, at, amount, source=MOB):
        return self.add(
            at,
            f"SWING_DAMAGE,{unit(source)},{unit(ME)},{source[0]},{ADVANCED},"
            f"{amount},{amount},-1,1,0,0,0,nil,nil,nil",
        )

    def kill(self, at, who):
        return self.add(at, f"PARTY_KILL,{unit(ME)},{unit(who)},0")

    def write(self) -> Path:
        out = []
        for at, body in sorted(self.lines, key=lambda x: x[0]):
            whole = int(at)
            d = datetime.fromtimestamp(whole)
            out.append(f"{d.month}/{d.day}/{d.year} {d:%H:%M:%S}.{round((at - whole) * 10000):04d}  {body}\n")
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.path.write_text("".join(out))
        return self.path


class DeskEnv:
    def __init__(self, tmp: Path):
        self.root = tmp / "sessions"
        self.inbox = tmp / "inbox"
        self.wow = tmp / "wow"
        self.logs = self.wow / "Logs"
        self.root.mkdir()
        self.logs.mkdir(parents=True)

    def env(self) -> dict[str, str]:
        return {
            **os.environ,
            "PEPITE_DIR": str(self.root),
            "PEPITE_INBOX": str(self.inbox),
            "PEPITE_WOW": str(self.wow),
            "PEPITE_CAP_GB": "120",
            "PEPITE_T3_PROJECT": "",
        }


def use_media(media: Path, root: Path, *, start=START, splits=(), game=None) -> Path:
    d = root / session_name(start)
    shutil.copytree(media / "hls", d)
    lines = (d / "index.m3u8").read_text().splitlines()
    elapsed = 0.0
    for i, line in enumerate(lines[:-1]):
        if line.startswith("#EXTINF:"):
            elapsed += float(line[8:].split(",")[0])
            written = start + SKEW + elapsed
            os.utime(d / lines[i + 1].strip(), (written, written))
    if splits:
        (d / "splits").write_text("".join(f"{s}\n" for s in splits))
    if game is not None:
        (d / "game").write_text(game + "\n")
    return d


def inbox_metadata(desk: DeskEnv):
    return [p for p in desk.inbox.glob("*.json") if not p.name.endswith(".pepite.json")]


def dominant(rgb):
    return ("red", "green", "blue")[rgb.index(max(rgb))] if max(rgb) - min(rgb) > 80 else None


def wait_until(predicate):
    for _ in range(100):
        if predicate():
            return
        time.sleep(0.08)
    raise AssertionError("Native editor did not reach the expected state")


def wait_for_frame(frame, previous=None):
    for _ in range(100):
        current = frame()
        if current and current != previous:
            return current
        time.sleep(0.1)
    raise AssertionError("No new video frame appeared in the native window")


@contextmanager
def clipper(desk: DeskEnv, tmp_path: Path, *, video=True, picker=False, binary=None):
    binary = binary or BINARY
    assert binary, "set PEPITE_DESKTOP to the pepite-desktop binary"
    with xvfb() as display:
        runtime = tmp_path / "runtime"
        runtime.mkdir(mode=0o700, exist_ok=True)
        env = dict(
            desk.env(),
            DISPLAY=display,
            XDG_SESSION_TYPE="x11",
            XDG_RUNTIME_DIR=str(runtime),
            HOME=str(tmp_path),
            PULSE_SERVER="unix:/dev/null",
            ALSOFT_DRIVERS="null",
        )
        for key in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS"):
            env.pop(key, None)
        command = [str(Path(binary).resolve())]
        if picker:
            # Start the portal on the test display with its own preferences and session bus.
            config = tmp_path / ".config/xdg-desktop-portal"
            config.mkdir(parents=True, exist_ok=True)
            (config / "portals.conf").write_text("[preferred]\ndefault=gtk\n")
            for key in list(env):
                if key.startswith(("DBUS_", "XDG_")) and key not in ("XDG_RUNTIME_DIR", "XDG_SESSION_TYPE"):
                    del env[key]
            env.update(GDK_BACKEND="x11", GSETTINGS_BACKEND="memory", LANG="C.UTF-8", LC_ALL="C.UTF-8",
                       NO_AT_BRIDGE="1", TMPDIR=str(tmp_path))
            command = ["dbus-run-session", "--", *command]
        with running(*command, env=env):
            def keys(*strokes):
                subprocess.run(["xdotool", "key", "--delay", "100", *strokes], env=env, check=True)

            def mouse(x, y, *actions):
                subprocess.run(
                    ["xdotool", "mousemove", "--window", window, str(x), str(y), *actions],
                    env=env,
                    check=True,
                )

            window = subprocess.check_output(
                ["xdotool", "search", "--sync", "--onlyvisible", "--name", "Library$"],
                env=env,
                timeout=20,
            ).splitlines()[0].decode()
            subprocess.run(["xdotool", "windowfocus", window], env=env, check=True)

            def frame(tab="Clip"):
                # Clip ignores keys until its video loads, and Library has enough colors to pass for one.
                if not showing(tab):
                    return None
                data = subprocess.check_output(
                    ["magick", "import", "-window", window, "-crop", "440x240+250+170",
                     "-format", "%k %#", "info:"],
                    env=env,
                    timeout=5,
                )
                count, signature = data.split()
                return signature if int(count) > 500 else None

            def pixel(x=450, y=250):
                rgb = subprocess.check_output(
                    ["magick", "import", "-window", window, "-crop", f"1x1+{x}+{y}",
                     "-depth", "8", "rgb:-"],
                    env=env,
                    timeout=5,
                )
                return dominant(rgb)

            def gold(crop):
                rgb = subprocess.check_output(
                    ["magick", "import", "-window", window, "-crop", crop,
                     "-depth", "8", "rgb:-"], env=env, timeout=5,
                )
                return any(r > 210 and g > 155 and b < 130 for r, g, b in zip(rgb[::3], rgb[1::3], rgb[2::3]))

            def showing(tab, *, action=None):
                title = subprocess.check_output(["xdotool", "getwindowname", window], env=env, timeout=5)
                if not title.strip().endswith(tab.encode()):
                    return False
                # The title changes before the window repaints. The gold underline moves with the new screen.
                if not gold({"Library": "20x1+510+58", "Clip": "20x1+611+58", "Studio": "20x1+710+58"}[tab]):
                    return False
                if action is None:
                    return True
                # These actions turn gold when their result or video frame is ready.
                return gold({
                    "Match": "80x26+1060+69",
                    "Continue in Clip": "90x16+190+191",
                    "Open in Clip": "125x54+1080+308",
                    "Export clip": "95x24+1105+756",
                }[action])

            def choose(path, *, wait_for_match=False):
                dialog = subprocess.check_output(
                    ["xdotool", "search", "--sync", "--onlyvisible", "--name", "^Open File$"],
                    env=env, timeout=20,
                ).splitlines()[0].decode()
                subprocess.run(["xdotool", "windowfocus", dialog], env=env, check=True)
                # GTK loads the initial folder and updates filename completion asynchronously.
                time.sleep(0.35)
                keys("ctrl+l")
                subprocess.run(["xdotool", "type", "--delay", "8", str(path)], env=env, check=True)
                time.sleep(0.4)
                keys("Return")
                wait_until(lambda: subprocess.run(
                    ["xdotool", "search", "--onlyvisible", "--name", "^Open File$"],
                    env=env, stdout=subprocess.DEVNULL,
                ).returncode == 1)
                subprocess.run(["xdotool", "windowfocus", window], env=env, check=True)
                if wait_for_match:
                    wait_until(lambda: showing("Clip", action="Match"))

            if video:
                keys("ctrl+2")
                wait_until(lambda: showing("Clip"))
                wait_for_frame(frame)
            if picker:
                yield keys, choose, frame, mouse, showing
            else:
                yield keys, frame if video else pixel, mouse, showing


def make_sync_media(path: Path) -> Path:
    # White flashes announce three visible events. The log clock crosses midnight.
    flashes = "between(n,40,47)+between(n,1370,1377)+between(n,2392,2399)"
    subprocess.run([
        "ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=160x90:r=20:d=122",
        "-vf", f"drawbox=0:0:48:48:black:fill,drawbox=0:0:48:48:white:fill:enable='{flashes}'",
        "-c:v", "libx264", "-preset", "ultrafast", "-g", "40", "-sc_threshold", "0", str(path),
    ], check=True, timeout=30)
    return path


def flash_times(video: Path) -> list[float]:
    # Measure the decoded video independently of the timeline and clip metadata.
    probe = subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
        "frame=best_effort_timestamp_time", "-of", "json", video,
    ], timeout=15)
    frames = json.loads(probe)["frames"]
    luma = subprocess.check_output([
        "ffmpeg", "-v", "error", "-xerror", "-i", video, "-vf", "crop=2:2:16:16,extractplanes=y",
        "-fps_mode", "passthrough", "-f", "rawvideo", "-",
    ], timeout=30)[::4]
    assert len(luma) == len(frames)
    return [float(frames[i]["best_effort_timestamp_time"]) for i, y in enumerate(luma)
            if y > 128 and (not i or luma[i - 1] <= 128)]


def saved_plays(desk: DeskEnv):
    desk.inbox.mkdir(parents=True, exist_ok=True)
    names = []
    for i, color in enumerate(("red", "green", "blue")):
        name = f"play-{color}.mp4"
        names.insert(0, name)
        clip = desk.inbox / name
        audio = [] if color == "blue" else ["-f", "lavfi", "-i", "sine=duration=2"]
        subprocess.run(
            ["ffmpeg", "-v", "error", "-f", "lavfi", "-i", f"color={color}:s=320x180:r=30:d=2",
             *audio, "-c:v", "libx264", "-c:a", "aac", str(clip)],
            check=True,
        )
        meta = dict(file=name, session="2026-11-20_20-00-00", part=0, start=0, end=1.7, events=[])
        sidecar = clip.with_suffix(".json")
        sidecar.write_text(json.dumps(meta))
        os.utime(sidecar, (T0 + i, T0 + i))
    return names


def seed_import(desk: DeskEnv, source_mp4: Path, *, paired: bool) -> str:
    stem = f"{datetime.now():%Y-%m-%d_%H-%M-%S}_{uuid.uuid4().hex}"
    folder = desk.inbox / ".imports" / stem
    folder.mkdir(parents=True)
    shutil.copy2(source_mp4, folder / "video.mp4")
    (folder / "metadata.json").write_text(json.dumps({"label": "Raid night.mp4"}))
    if paired:
        # Snapshot matching tests/fixtures/wow-v22.txt aligned to Ash kill at 2.5s
        t_ash = datetime(2026, 11, 20, 20, 0, 50, 400000, tzinfo=timezone.utc).timestamp()
        t_ember = datetime(2026, 11, 20, 20, 0, 56, 400000, tzinfo=timezone.utc).timestamp()
        t_gale = datetime(2026, 11, 20, 20, 1, 3, 400000, tzinfo=timezone.utc).timestamp()
        sync = {
            "version": 1,
            "revision": uuid.uuid4().hex,
            "index": 0,
            "video_t": 2.5,
            "snapshot": {
                "moments": [
                    {"at": t_ash, "kind": "kill", "who": "Ash"},
                    {"at": t_ember, "kind": "kill", "who": "Ember"},
                    {"at": t_gale, "kind": "interrupt", "who": "Gale", "spell": "Holy Light"},
                ],
                "crits": [],
                "zones": [],
                "breaks": [],
                "fights": [],
                "last_at": t_gale,
                "out": {},
                "inc": {},
                "evidence": [
                    [
                        [t_ash, 2, "Me", "killing_blow", "Me", "Ash", None, None, {}],
                        [t_ember, 3, "Me", "killing_blow", "Me", "Ember", None, None, {}],
                        [t_gale, 4, "Me", "interrupt", "Me", "Gale", 2139, "Counterspell",
                         {"interrupted": "Holy Light", "interrupted_id": 10329}],
                    ],
                    [],
                ],
            },
        }
        (folder / "sync.json").write_text(json.dumps(sync))
    return stem + ".mp4"


class NativeWindowTests(unittest.TestCase):
    media_dir: tempfile.TemporaryDirectory[str]
    media: Path

    @classmethod
    def setUpClass(cls):
        if not BINARY:
            raise unittest.SkipTest("set PEPITE_DESKTOP to test the native Clipper")
        if not (shutil.which("ffmpeg") and shutil.which("ffprobe")):
            raise unittest.SkipTest("needs ffmpeg and ffprobe")
        cls.media_dir = tempfile.TemporaryDirectory(prefix="pepite-media-")
        cls.media = Path(cls.media_dir.name)
        hls = cls.media / "hls"
        hls.mkdir()
        subprocess.run(
            [*MEDIA_COMMAND, "-t", "24", "-f", "hls", "-hls_time", "6", "-hls_list_size", "0",
             "-hls_playlist_type", "event", "-hls_segment_type", "fmp4",
             "-hls_fmp4_init_filename", "init.mp4",
             "-hls_segment_filename", str(hls / "seg%05d.m4s"), str(hls / "index.m3u8")],
            check=True,
        )
        subprocess.run([*MEDIA_COMMAND, "-t", "20", str(cls.media / "old.mp4")], check=True)

    @classmethod
    def tearDownClass(cls):
        if hasattr(cls, "media_dir"):
            cls.media_dir.cleanup()

    def setUp(self):
        self.tmp_dir = tempfile.TemporaryDirectory(prefix="pepite-test-")
        self.tmp_path = Path(self.tmp_dir.name)
        self.desk = DeskEnv(self.tmp_path)

    def tearDown(self):
        self.tmp_dir.cleanup()

    def assertApprox(self, a: float, b: float, tol: float = 0.1):
        self.assertLessEqual(abs(a - b), tol, f"{a} != {b} (±{tol})")

    def test_first_launch_and_sample_export(self):
        from smoke import first_launch
        first_launch(str(Path(BINARY).resolve()))

    def test_existing_install_preserves_recordings_and_hyprland_settings(self):
        home = self.tmp_path
        self.desk.inbox = home / "Documents/projects/wow-videos/inbox"
        self.desk.root = home / "Custom recording folder"
        self.desk.root.mkdir()
        recording = self.desk.root / "2024-01-15_20-00-00.mp4"
        shutil.copyfile(self.media / "old.mp4", recording)
        config = home / ".config/hypr/hyprland.conf"
        config.parent.mkdir(parents=True)
        config.write_text(
            f"env = PEPITE_DIR,{self.desk.root}\n"
            "exec-once = /usr/bin/pepite autostart\n"
            "bind = ALT, F10, exec, /usr/bin/pepite open\n"
            "bind = ALT, F11, exec, /usr/bin/pepite split\n"
            "bind = ALT, F12, exec, /usr/bin/pepite tag\n"
        )
        name = seed_import(self.desk, self.media / "old.mp4", paired=True)
        folder = self.desk.inbox / ".imports" / name.removesuffix(".mp4")
        before = {p: p.read_bytes() for p in (config, recording, *folder.iterdir())}
        env = self.desk.env()
        del env["PEPITE_INBOX"]
        env["PEPITE_PORT"] = "obsolete"
        with patch.object(self.desk, "env", return_value=env):
            with clipper(self.desk, home) as (keys, _, _, _):
                keys("Right", "Right", "i", "l", "o", "ctrl+Return")
                wait_until(lambda: inbox_metadata(self.desk))
        [sidecar] = inbox_metadata(self.desk)
        meta = json.loads(sidecar.read_text())
        self.assertEqual(meta["session"], name)
        self.assertEqual([e["who"] for e in meta["events"]], ["Ash", "Ember"])
        self.assertFalse((home / "Videos/pepite").exists())
        for path, data in before.items():
            self.assertEqual(path.read_bytes(), data, str(path))

    def test_seek_back_from_a_live_edge_without_waiting_for_new_footage(self):
        session = use_media(self.media, self.desk.root)
        playlist = session / "index.m3u8"
        playlist.write_text(playlist.read_text().replace("#EXT-X-ENDLIST", ""))
        (self.desk.root / ".live").write_text(session.name)
        with clipper(self.desk, self.tmp_path) as (keys, frame, _, _):
            keys("l", "l", "l")
            time.sleep(0.5)
            edge = frame()
            keys("j")
            wait_for_frame(frame, edge)

    def test_keep_and_reopen_a_named_cut(self):
        source = use_media(self.media, self.desk.root)
        with clipper(self.desk, self.tmp_path) as (keys, frame, mouse, showing):
            keys("Right", "Right", "i", "l", "o", "ctrl+q", "Escape")
            wait_until(lambda: showing("Clip"))
            mouse(1054, 84, "click", "1")
            wait_until(lambda: list(self.desk.root.glob("*/keep")))
            mouse(745, 768, "click", "1")
            keys("w", "i", "n", "Return", "ctrl+Return")
            wait_until(lambda: list(self.desk.inbox.glob("*_win-*.json")))
            keys("ctrl+z", "ctrl+1")
            wait_until(lambda: frame("Library"))
            mouse(202, 677, "click", "1")
            wait_until(lambda: showing("Clip"))
            mouse(745, 768, "click", "1")
            keys("ctrl+a", "a", "l", "t", "Return", "ctrl+Return")
            wait_until(lambda: list(self.desk.inbox.glob("*_alt-*.json")))
        clips = [json.loads(sidecar.read_text()) for sidecar in inbox_metadata(self.desk)]
        self.assertEqual({clip["note"] for clip in clips}, {"win", "alt"})
        for clip in clips:
            self.assertEqual(clip["session"], source.name)
            self.assertApprox(clip["start"], 2)
            self.assertApprox(clip["end"], 12)

    def test_zoom_and_scrub_outside_timeline(self):
        use_media(self.media, self.desk.root)
        with clipper(self.desk, self.tmp_path) as (keys, _, mouse, _):
            mouse(620, 706, "click", "4")
            mouse(280, 706, "mousedown", "1")
            mouse(620, 600, "mouseup", "1")
            keys("i")
            mouse(1195, 706, "click", "1")
            keys("o", "ctrl+Return")
            wait_until(lambda: inbox_metadata(self.desk))
        [sidecar] = inbox_metadata(self.desk)
        meta = json.loads(sidecar.read_text())
        self.assertApprox(meta["start"], 12)
        self.assertTrue(12.5 < meta["end"] < 23)

    def test_game_overview_keeps_full_part_when_trimming(self):
        use_media(self.media, self.desk.root)
        CombatLog(self.desk.logs, T0 - 5).kill(T0 + 18, foe("Vexen")).taken(T0 + 8, 3200).write()
        with clipper(self.desk, self.tmp_path) as (keys, _, mouse, _):
            keys("Right", "Right", "i")
            mouse(41, 706, "click", "--repeat", "6", "4")
            mouse(924, 577, "click", "1")
            keys("o", "ctrl+Return")
            wait_until(lambda: inbox_metadata(self.desk))
        [sidecar] = inbox_metadata(self.desk)
        meta = json.loads(sidecar.read_text())
        self.assertApprox(meta["start"], 2)
        self.assertTrue(12 <= meta["end"] < 14)

    def test_pan_from_a_game_marker_keeps_playback_and_moves_the_seek_target(self):
        use_media(self.media, self.desk.root)
        CombatLog(self.desk.logs, T0 - 5).kill(T0 + 12, foe("Vexen")).taken(T0 + 8, 3200).write()
        with clipper(self.desk, self.tmp_path) as (keys, _, mouse, _):
            keys("Right", "Right")
            mouse(656, 600, "click", "--repeat", "8", "4")
            mouse(656, 577, "mousedown", "1")
            mouse(120, 470, "mouseup", "1")
            keys("i")
            mouse(656, 600, "click", "1")
            keys("o", "ctrl+Return")
            wait_until(lambda: inbox_metadata(self.desk))
        [sidecar] = inbox_metadata(self.desk)
        meta = json.loads(sidecar.read_text())
        self.assertApprox(meta["start"], 2)
        self.assertApprox(meta["end"], 14.5)

    def test_zoom_keeps_a_marker_under_the_pointer_and_show_all_restores_the_scale(self):
        use_media(self.media, self.desk.root)
        CombatLog(self.desk.logs, T0 - 5).kill(T0 + 18, foe("Vexen")).taken(T0 + 8, 3200).write()
        with clipper(self.desk, self.tmp_path) as (keys, _, mouse, _):
            mouse(919, 577, "click", "--repeat", "8", "4")
            mouse(919, 577, "click", "1")
            keys("space", "i")
            mouse(224, 552, "click", "1")
            mouse(1013, 600, "click", "1")
            keys("o", "ctrl+Return")
            wait_until(lambda: inbox_metadata(self.desk))
        [sidecar] = inbox_metadata(self.desk)
        meta = json.loads(sidecar.read_text())
        self.assertTrue(12 <= meta["start"] < 14)
        self.assertApprox(meta["end"], 20)

    def test_browsing_moments_preserves_the_zoomed_cut(self):
        use_media(self.media, self.desk.root)
        CombatLog(self.desk.logs, T0 - 5).taken(T0 + 6, 3200).kill(T0 + 20, foe("Vexen")).write()
        with clipper(self.desk, self.tmp_path) as (keys, _, mouse, _):
            mouse(388, 604, "click", "1")
            keys("i", "Right", "Right", "o")
            mouse(375, 706, "click", "--repeat", "8", "4")
            keys("n")
            mouse(375, 706, "click", "1")
            keys("o", "ctrl+Return")
            wait_until(lambda: inbox_metadata(self.desk))
        [sidecar] = inbox_metadata(self.desk)
        meta = json.loads(sidecar.read_text())
        self.assertApprox(meta["start"], 6)
        self.assertApprox(meta["end"], 7)

    def test_clip_from_second_part(self):
        use_media(self.media, self.desk.root, splits=(1,))
        CombatLog(self.desk.logs, T0 - 5).kill(T0 + 10, foe("Vexen")).write()
        with clipper(self.desk, self.tmp_path) as (keys, frame, _, _):
            keys("Right", "Right", "i", "l", "o")
            keys("p")
            first = wait_for_frame(frame)
            wait_for_frame(frame, first)
            keys("space", "ctrl+Return")
            for _ in range(100):
                if inbox_metadata(self.desk):
                    break
                time.sleep(0.1)
        [sidecar] = inbox_metadata(self.desk)
        meta = json.loads(sidecar.read_text())
        self.assertEqual(meta["mode"], "exact")
        self.assertEqual(meta["part"], 1)
        self.assertApprox(meta["start"], 2)
        self.assertApprox(meta["end"], 12)
        self.assertApprox(meta["session_time"], 8)
        [event] = meta["events"]
        self.assertEqual(event["who"], "Vexen")
        clip = sidecar.with_suffix(".mp4")
        probe = json.loads(subprocess.check_output([
            "ffprobe", "-v", "error", "-show_entries", "stream=codec_type:format=duration",
            "-of", "json", str(clip),
        ]))
        self.assertEqual({s["codec_type"] for s in probe["streams"]}, {"video", "audio"})
        duration = float(probe["format"]["duration"])
        self.assertTrue(9.9 <= duration <= 11.1)
        self.assertApprox(event["t"], duration - 8, 0.15)
        self.assertEqual(meta["file"], clip.name)

    def test_clip_restores_marks_and_undo_after_changing_parts(self):
        use_media(self.media, self.desk.root, splits=(1,))
        with clipper(self.desk, self.tmp_path) as (keys, frame, mouse, showing):
            keys("Right", "Right", "i", "l", "o", "Right", "o")
            previous = wait_for_frame(frame)
            keys("ctrl+1")
            wait_until(lambda: showing("Library"))
            mouse(1161, 94, "click", "1")
            wait_until(lambda: showing("Library", action="Continue in Clip"))
            mouse(300, 274, "click", "1")
            wait_for_frame(frame, previous)
            keys("Right", "i", "ctrl+1")
            wait_until(lambda: showing("Library"))
            mouse(300, 175, "click", "1")
            wait_for_frame(frame)
            keys("ctrl+z", "ctrl+Return")
            wait_until(lambda: inbox_metadata(self.desk))
        [sidecar] = inbox_metadata(self.desk)
        meta = json.loads(sidecar.read_text())
        self.assertEqual(meta["part"], 1)
        self.assertApprox(meta["start"], 2)
        self.assertApprox(meta["end"], 12)

    def _run_import_after_restart(self, *, paired: bool, mode: str):
        name = seed_import(self.desk, self.media / "old.mp4", paired=paired)
        with clipper(self.desk, self.tmp_path) as (keys, _, _, _):
            if mode == "fast":
                keys("f")
            keys("Right", "Right", "i", "l", "o", "ctrl+Return")
            wait_until(lambda: inbox_metadata(self.desk))
        [sidecar] = inbox_metadata(self.desk)
        meta = json.loads(sidecar.read_text())
        self.assertEqual(meta["mode"], mode)
        self.assertEqual(meta["session"], name)
        self.assertApprox(meta["start"], 2)
        self.assertApprox(meta["end"], 12)
        gameplay = sidecar.with_suffix(".pepite.json")
        self.assertEqual(gameplay.is_file(), paired)
        if paired:
            self.assertEqual(
                [e["target"] for e in json.loads(gameplay.read_text())["events"]
                 if e["type"] == "killing_blow"],
                ["Ash", "Ember"],
            )
            first, second = meta["events"]
            self.assertEqual((first["who"], second["who"]), ("Ash", "Ember"))
            self.assertEqual(second["multi"], 2)
            duration = float(subprocess.check_output([
                "ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0",
                str(sidecar.with_suffix(".mp4")),
            ]))
            self.assertApprox(first["t"], duration - 9.5, 0.15)
            self.assertApprox(second["t"], duration - 3.5, 0.15)
        else:
            self.assertEqual(meta["events"], [])
        self.assertGreater(sidecar.with_suffix(".mp4").stat().st_size, 0)

    def test_clip_from_import_unpaired_exact(self):
        self._run_import_after_restart(paired=False, mode="exact")

    def test_clip_from_import_paired_exact(self):
        self._run_import_after_restart(paired=True, mode="exact")

    def test_clip_from_import_paired_fast(self):
        self._run_import_after_restart(paired=True, mode="fast")

    @needs_picker
    def test_import_and_relink_through_native_picker(self):
        source = self.tmp_path / "Raid night.mp4"
        shutil.copyfile(self.media / "old.mp4", source)
        mkv = self.tmp_path / "Arena.mkv"
        subprocess.run(["ffmpeg", "-v", "error", "-i", source, "-c", "copy", mkv], check=True)
        imports = self.desk.inbox / ".imports"
        with clipper(self.desk, self.tmp_path, video=False, picker=True) as (keys, choose, frame, _, showing):
            keys("ctrl+i")
            choose(source)
            wait_until(lambda: showing("Clip"))
            wait_for_frame(frame)
            [copy] = imports.glob("*/video.mp4")
            self.assertEqual(copy.read_bytes(), source.read_bytes())
            keys("ctrl+i")
            choose(mkv)
            wait_until(lambda: len(list(imports.glob("*/video.mp4"))) == 2)

        moved = copy.rename(self.tmp_path / "Moved.mp4")
        with clipper(self.desk, self.tmp_path, video=False, picker=True) as (keys, choose, frame, _, showing):
            keys("ctrl+f", "r", "a", "i", "d", "Return", "Return")
            choose(moved)
            wait_until(lambda: showing("Clip"))
            wait_for_frame(frame)
            self.assertEqual(copy.read_bytes(), source.read_bytes())
            self.assertEqual(len(list(imports.iterdir())), 2)
            keys("Right", "Right", "i", "l", "o", "ctrl+Return")
            wait_until(lambda: inbox_metadata(self.desk))
        [sidecar] = inbox_metadata(self.desk)
        meta = json.loads(sidecar.read_text())
        self.assertEqual(meta["session"], copy.parent.name + ".mp4")
        check_clip(self.desk.inbox, meta, 2, 12)

    def _check_sync_exports(self, keys, *, part, elapsed, length, cues):
        def export(*strokes):
            old = set(inbox_metadata(self.desk))
            keys(*strokes, "ctrl+Return")
            [sidecar] = wait_for("exported clip", lambda: set(inbox_metadata(self.desk)) - old)
            return sidecar, json.loads(sidecar.read_text())

        # Select one second after a keyframe. Fast includes that extra second.
        keys("Right", "i", *(["l"] * (length // 10)), "o")
        for mode, key, offset in [("exact", "e", 0), ("fast", "f", 1)]:
            with self.subTest(mode=mode):
                sidecar, meta = export(key)
                self.assertEqual((meta["game"], meta["part"], meta["mode"]), ("wow", part, mode))
                self.assertApprox(meta["start"], 1)
                self.assertApprox(meta["end"], length + 1)
                self.assertApprox(meta["session_time"], elapsed + 1)
                self.assertApprox(meta["offset"], offset, 0.05)
                events = meta["events"]
                companion = json.loads(sidecar.with_suffix(".pepite.json").read_text())["events"]
                self.assertEqual([e["who"] for e in events], list(cues))
                self.assertEqual([e["target"] for e in companion], list(cues))
                flashes = flash_times(sidecar.with_suffix(".mp4"))
                for t, cue, event, fact in zip(flashes, cues.values(), events, companion, strict=True):
                    self.assertApprox(t, cue - elapsed - 1 + offset, 0.05)
                    self.assertApprox(event["t"], t, 0.15)
                    self.assertApprox(fact["t"], t, 0.15)

        # Navigate to the last moment in the reopened editor. Mark this play
        # should put the visible cue 20 seconds into a shorter clip.
        sidecar, meta = export("shift+n", "c", "e")
        self.assertApprox(meta["session_time"], cues["Gale"] - 20, 0.15)
        [event] = meta["events"]
        self.assertEqual(event["who"], "Gale")
        [flash] = flash_times(sidecar.with_suffix(".mp4"))
        self.assertApprox(flash, 20, 0.15)
        self.assertApprox(event["t"], flash, 0.15)

    @needs_picker
    def test_match_wow_log_and_reopen_before_export(self):
        video = make_sync_media(self.tmp_path / "midnight.mkv")
        log = self.tmp_path / "Raid.txt"
        fixture = REPO / "tests/fixtures/wow-v22-midnight.txt"
        shutil.copyfile(fixture, log)
        with clipper(self.desk, self.tmp_path, video=False, picker=True) as (keys, choose, frame, _, showing):
            keys("ctrl+i")
            choose(video)
            wait_until(lambda: showing("Clip"))
            wait_for_frame(frame)
            [local_video] = (self.desk.inbox / ".imports").glob("*/video.mp4")
            sync = local_video.with_name("sync.json")
            keys("Right", "i", "l", "o", "e", "ctrl+Return")
            [sidecar] = wait_for("unpaired export", lambda: inbox_metadata(self.desk))
            meta = json.loads(sidecar.read_text())
            self.assertEqual(meta["session"], local_video.parent.name + ".mp4")
            self.assertEqual(meta["events"], [])
            self.assertFalse(sidecar.with_suffix(".pepite.json").exists())
            check_clip(self.desk.inbox, meta, 1, 11, audio=False)
            [flash] = flash_times(sidecar.with_suffix(".mp4"))
            self.assertApprox(flash, 1, 0.05)

        # Reopen the managed copy with the original MKV gone, then pair that same recording.
        video.unlink()
        with clipper(self.desk, self.tmp_path, picker=True) as (keys, choose, frame, mouse, _):
            start = wait_for_frame(frame)
            keys("Right", "Right")
            wait_for_frame(frame, start)
            keys("ctrl+g")
            choose(log, wait_for_match=True)
            # Replacing a file leaves the original open handle readable.
            previous = frame()
            changed = self.tmp_path / "changed.txt"
            changed.write_text(log.read_text().replace("Ash-", "Blaze-"))
            changed.replace(log)
            mouse(640, 82, "click", "1")
            wait_for_frame(frame, previous)
            self.assertFalse(sync.exists())
            keys("Escape")
            shutil.copyfile(fixture, log)
            keys("ctrl+g")
            choose(log, wait_for_match=True)
            mouse(640, 82, "click", "1")
            wait_until(sync.exists)
            self.assertApprox(json.loads(sync.read_text())["video_t"], 2, 0.05)

        log.unlink()
        with clipper(self.desk, self.tmp_path) as (keys, _, _, _):
            self._check_sync_exports(keys, part=0, elapsed=0, length=120,
                                     cues={"Ash": 2, "Ember": 68.5, "Gale": 119.6})
        for path in inbox_metadata(self.desk):
            self.assertEqual(json.loads(path.read_text())["session"], meta["session"])

    def test_split_wow_recording_with_clock_step(self):
        video = make_sync_media(self.tmp_path / "midnight.mp4")
        hls = self.tmp_path / "hls"
        hls.mkdir()
        subprocess.run([
            "ffmpeg", "-v", "error", "-i", video, "-c", "copy", "-f", "hls", "-hls_time", "6",
            "-hls_list_size", "0", "-hls_playlist_type", "event", "-hls_segment_type", "fmp4",
            "-hls_fmp4_init_filename", "init.mp4", "-hls_segment_filename", hls / "seg%05d.m4s",
            hls / "index.m3u8",
        ], check=True, timeout=30)
        session = use_media(self.tmp_path, self.desk.root, splits=(10,), game="wow")
        # The PC clock advances by 600 ms after 84 s. Only the last kill sees the step.
        for segment in sorted(session.glob("*.m4s"))[14:]:
            written = segment.stat().st_mtime + 0.6
            os.utime(segment, (written, written))
        log = CombatLog(self.desk.logs, T0)
        log.kill(T0 + 2, foe("Ash")).kill(T0 + 68.5, foe("Ember")).kill(T0 + 119.6 + 0.6, foe("Gale")).write()
        with clipper(self.desk, self.tmp_path) as (keys, _, _, _):
            self._check_sync_exports(keys, part=1, elapsed=60, length=60, cues={"Ember": 68.5, "Gale": 119.6})

    def test_native_montage(self):
        blue, green, red = saved_plays(self.desk)
        with clipper(self.desk, self.tmp_path, video=False) as (keys, pixel, mouse, showing):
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
            studio = self.desk.inbox / "studio"
            wait_until(lambda: list(studio.glob("*/project.json")))
            [project] = studio.glob("*/project.json")
            saved = json.loads(project.read_text())
            cuts = saved["sequence"]
            self.assertEqual([cut["file"] for cut in cuts], [red, blue, green])
            self.assertApprox(cuts[1]["start"], 1)
            wait_until(green_library_poster)
            keys("ctrl+o")
            wait_until(lambda: showing("Studio") and pixel() == "red")

        # A new process must load the saved sequence and trims before rendering.
        with clipper(self.desk, self.tmp_path, video=False) as (keys, pixel, _, showing):
            wait_until(lambda: pixel(390) == "blue")
            keys("ctrl+o")
            wait_until(lambda: showing("Studio") and pixel() == "red")
            keys("space")
            wait_until(lambda: pixel(450) == "blue")
            wait_until(lambda: pixel() == "green")
            keys("ctrl+Return")
            wait_until(lambda: list((project.parent / "renders").glob("*.mp4")))
            [video] = (project.parent / "renders").glob("*.mp4")
        duration = subprocess.check_output([
            "ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(video),
        ])
        self.assertApprox(float(duration), 5, 0.12)
        for t, color in [(1, "red"), (2.5, "blue"), (3.5, "green")]:
            rgb = subprocess.check_output([
                "ffmpeg", "-v", "error", "-ss", str(t), "-i", str(video),
                "-vf", "scale=1:1", "-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-",
            ])
            self.assertEqual(dominant(rgb), color)

    def test_append_to_active_and_saved_montage(self):
        blue, green, red = saved_plays(self.desk)
        with clipper(self.desk, self.tmp_path, video=False) as (keys, pixel, mouse, showing):
            wait_until(lambda: pixel() == "blue")
            keys("a", "Down", "Return")
            wait_until(lambda: showing("Studio") and pixel() == "blue")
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
            studio = self.desk.inbox / "studio"
            wait_until(lambda: list(studio.glob("*/project.json")))
            [project] = studio.glob("*/project.json")
            original = json.loads(project.read_text())
            self.assertEqual(original["brief"], "tight")
            self.assertEqual([c["file"] for c in original["sequence"]], [blue, green])
            self.assertApprox(original["sequence"][0]["start"], 1)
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
            self.assertEqual(updated["brief"], original["brief"])
            self.assertEqual(updated["sequence"][:-1], original["sequence"])
            self.assertEqual(updated["sequence"][-1]["file"], red)

    def test_native_finder_opens_editable_cut_and_exports(self):
        session = use_media(self.media, self.desk.root)
        (CombatLog(self.desk.logs, T0 - 5)
         .zone(T0, 529, "Arathi Basin")
         .kill(T0 + 10, foe("Vexen"))
         .kill(T0 + 14, foe("Kaelen"))
         .write())
        # Hold the first library scan at the split list until the user has opened Finder.
        splits = session / "splits"
        os.mkfifo(splits)
        with clipper(self.desk, self.tmp_path, video=False) as (keys, _, _, showing):
            with splits.open("r+b", buffering=0):
                keys("ctrl+shift+f", "a", "r", "a", "t", "h", "i")
                splits.unlink()
            keys("Tab", "k", "a", "e", "l", "e", "n", "Return")
            wait_for("the first Finder result", lambda: showing("Library", action="Open in Clip"))
            keys("Return")
            wait_for("an exportable Finder cut", lambda: showing("Clip", action="Export clip"))
            keys("ctrl+Return")
            [sidecar] = wait_for("the Finder export", lambda: inbox_metadata(self.desk))
        meta = json.loads(sidecar.read_text())
        self.assertEqual([e["who"] for e in meta["events"]], ["Vexen", "Kaelen"])
        self.assertApprox(meta["start"], 0)
        self.assertApprox(meta["end"], 19)

    def test_native_studio_opens_short_project_and_saves_revision(self):
        blue, _, _ = saved_plays(self.desk)
        project_id = uuid.uuid4().hex
        folder = self.desk.inbox / "studio" / project_id
        (folder / "renders").mkdir(parents=True)
        project_path = folder / "project.json"
        project_path.write_text(json.dumps({
            "id": project_id,
            "rev": 1,
            "updated": datetime.now(timezone.utc).isoformat(timespec="microseconds").replace("+00:00", "Z"),
            "title": "Short test",
            "format": "short",
            "brief": "Cut tight.",
            "clips": [blue],
        }))

        with clipper(self.desk, self.tmp_path, video=False) as (keys, pixel, _, showing):
            wait_until(lambda: pixel(390) == "blue")
            keys("ctrl+o")
            wait_until(lambda: showing("Studio") and pixel(450) == "blue")
            keys("Right", "i", "ctrl+s")
            wait_until(lambda: json.loads(project_path.read_text())["rev"] == 2)
        saved = json.loads(project_path.read_text())
        self.assertEqual(saved["format"], "short")
        self.assertEqual(saved["brief"], "Cut tight.")
        self.assertApprox(saved["sequence"][0]["start"], 1)


if __name__ == "__main__":
    installed = "--installed" in sys.argv
    if installed:
        sys.argv.remove("--installed")
        if not __debug__:
            raise SystemExit("Run installed editor checks with assertions enabled")
        BINARY = INSTALLED
    result = unittest.main(verbosity=2, exit=False).result
    if installed and result.skipped:
        raise SystemExit("Installed editor checks must run without skips")
    sys.exit(not result.wasSuccessful())
