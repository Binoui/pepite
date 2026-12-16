"""The recorder: when it starts and stops, how it tidies the folder, and what the hotkeys do.

gpu-screen-recorder, systemd and notify-send are replaced by small scripts on PATH that write down how they
were called.
"""

import os
import subprocess
import sys
import time
from dataclasses import replace
from pathlib import Path

import pytest

from pepite.config import Config
from pepite.games import GAMES, Game
from pepite.recorder import Recorder, game_running, monitor
from pepite.store import Store, room
from conftest import START, folder_size, make_session, session_name

# stands in for gpu-screen-recorder: writes a playlist and one piece, closes the playlist when interrupted
FAKE_GSR = """#!/usr/bin/env bash
echo "$@" > "$CALLS/gsr"
while [ $# -gt 0 ]; do [ "$1" = -o ] && out=$2; shift; done
d=$(dirname "$out")
: > "$d/init.mp4"; echo piece > "$d/seg00000.m4s"
printf '#EXTM3U\\n#EXTINF:6.000000,\\nseg00000.m4s\\n' > "$out"
trap 'echo "#EXT-X-ENDLIST" >> "$out"; exit 0' INT
while :; do sleep 0.02; done
"""


def wait_for(check, seconds=3.0):
    end = time.time() + seconds
    while time.time() < end:
        if check():
            return True
        time.sleep(0.02)
    return False


def config(root: Path, **over) -> Config:
    return replace(Config.from_env({"PEPITE_DIR": str(root), "GSR_MONITOR": "HDMI-1"}), **over)


def test_records_while_the_game_runs(tmp_path, fakes):
    fakes("gpu-screen-recorder", FAKE_GSR)
    store, playing = Store(tmp_path / "sessions"), [False]
    rec = Recorder(config(store.root), store, running=lambda proc: playing[0])
    rec.start()
    rec.tick()
    assert store.live_name() == "" and list(store.root.iterdir()) == []

    playing[0] = True
    rec.tick()
    name = store.live_name()
    assert name and (store.root / name).is_dir()
    playlist = store.root / name / "index.m3u8"
    assert wait_for(lambda: playlist.exists() and "seg00000" in playlist.read_text())
    args = (fakes.calls / "gsr").read_text()
    assert "-w HDMI-1 " in args and "-a app:World of Warcraft " in args and f"-o {playlist}" in args
    assert f"hls_segment_filename={store.root / name}/seg%05d.m4s" in args
    rec.tick()
    assert store.live_name() == name  # still the same recording

    playing[0] = False
    rec.tick()
    assert store.live_name() == ""
    assert playlist.read_text().endswith("#EXT-X-ENDLIST\n")
    assert [s.name for s in store.sessions()] == [name]


def test_a_recorder_that_dies_is_started_again(tmp_path, fakes):
    fakes("gpu-screen-recorder", "#!/bin/sh\nexit 1\n")
    store = Store(tmp_path / "sessions")
    rec = Recorder(config(store.root), store, running=lambda proc: True)
    rec.start()
    rec.tick()
    first = rec.gsr
    assert first.wait(3) == 1
    rec.tick()  # notices, drops the folder that got no piece, tries again
    assert rec.gsr is not first and store.live_name()
    rec.stop()
    assert store.live_name() == ""


def test_recording_writes_the_game_with_wow_overrides(tmp_path, fakes, capsys):
    fakes("gpu-screen-recorder", FAKE_GSR)
    root = tmp_path / "sessions"
    cfg = Config.from_env({"PEPITE_DIR": str(root), "GSR_MONITOR": "HDMI-1",
                           "PEPITE_PROC": "Other.exe", "PEPITE_AUDIO": "WoW Audio"})
    rec = Recorder(cfg, Store(root), running=lambda proc: proc == "Other.exe")
    rec.start()
    try:
        rec.tick()
        name = (root / ".live").read_text().strip()
        assert (root / name / "game").read_text() == "wow\n"
        assert f"World of Warcraft running, recording {name}" in capsys.readouterr().out
        assert wait_for((root / name / "index.m3u8").exists)
        assert "-a app:WoW Audio " in (fakes.calls / "gsr").read_text()
    finally:
        rec.stop()


def test_another_games_process_starts_its_own_session(tmp_path, fakes):
    fakes("gpu-screen-recorder", FAKE_GSR)
    root = tmp_path / "sessions"
    other = Game("other", "Other Game", lambda cfg: ("Other.exe", "other"), lambda cfg: "Other Audio",
                 GAMES["wow"].timeline)
    rec = Recorder(config(root), Store(root), running=lambda proc: proc == "other",
                   games=(*GAMES.values(), other))
    rec.start()
    try:
        rec.tick()
        name = (root / ".live").read_text().strip()
        assert (root / name / "game").read_text() == "other\n"
        assert wait_for((root / name / "index.m3u8").exists)
        assert "-a app:Other Audio " in (fakes.calls / "gsr").read_text()
    finally:
        rec.stop()


@pytest.mark.parametrize("close_fails", [False, True])
def test_collector_starts_after_begin_and_stops_before_end(tmp_path, fakes, capsys, close_fails):
    fakes("gpu-screen-recorder", FAKE_GSR)
    root = tmp_path / "sessions"
    log_order: list[str] = []

    class FakeCollector:
        def close(self) -> None:
            assert (root / ".live").is_file()
            log_order.append("closed")
            if close_fails:
                raise OSError("collector close failed")

    def start_collector(cfg, emit):
        live = (root / ".live").read_text().strip()
        assert (root / live / "game").read_text() == "other\n"
        emit([{"at": 100.0, "kind": "map", "name": "de_mirage"}])
        log_order.append("started")
        return FakeCollector()

    other = Game("other", "Other Game", lambda cfg: ("other-proc",), lambda cfg: "Other Audio",
                 GAMES["wow"].timeline, collector=start_collector)
    playing = [True]
    rec = Recorder(config(root), Store(root), running=lambda proc: playing[0] and proc == "other-proc",
                   games=(other,))
    rec.start()
    rec.tick()
    name = (root / ".live").read_text().strip()
    assert log_order == ["started"]
    assert wait_for((root / name / "index.m3u8").exists)
    assert "de_mirage" in (root / name / "events.jsonl").read_text()

    playing[0] = False
    rec.tick()
    if close_fails:
        assert "could not close event collector: collector close failed" in capsys.readouterr().out
    assert log_order == ["started", "closed"]
    assert not (root / ".live").exists()

    def broken_collector(cfg, emit):
        raise RuntimeError("port taken")

    broken = Game("broken", "Broken Game", lambda cfg: ("broken-proc",), lambda cfg: "Broken Audio",
                  GAMES["wow"].timeline, collector=broken_collector)
    rec2 = Recorder(config(root), Store(root), running=lambda proc: proc == "broken-proc", games=(broken,))
    rec2.start()
    try:
        rec2.tick()
        assert (root / ".live").is_file()
        assert "Broken Game events off: port taken" in capsys.readouterr().out
    finally:
        rec2.stop()


def test_finalize_closes_what_a_crash_left_open(tmp_path):
    store = Store(tmp_path)
    crashed = make_session(tmp_path, start=START, closed=False)
    live = make_session(tmp_path, start=START + 3600, closed=False)
    done = make_session(tmp_path, start=START + 7200)
    empty = tmp_path / session_name(START + 9000)
    empty.mkdir()
    (tmp_path / "my-notes").mkdir()
    (tmp_path / ".live").write_text(live.name + "\n")
    before = (done / "index.m3u8").read_text()

    assert store.finalize() == [crashed.name]
    assert (crashed / "index.m3u8").read_text().endswith("seg00005.m4s\n#EXT-X-ENDLIST\n")
    assert "#EXT-X-ENDLIST" not in (live / "index.m3u8").read_text()
    assert (done / "index.m3u8").read_text() == before
    assert not empty.exists() and (tmp_path / "my-notes").is_dir()
    assert store.finalize() == []


def test_prune_deletes_the_oldest_until_the_folder_fits(tmp_path):
    store = Store(tmp_path)
    a = make_session(tmp_path, start=START)
    b = make_session(tmp_path, start=START + 3600)
    c = make_session(tmp_path, start=START + 7200)
    (tmp_path / "keep.txt").write_text("not a session")
    one = folder_size(a)
    sizes = store.sizes()

    assert store.prune(3 * one) == []
    (tmp_path / ".live").write_text(a.name + "\n")  # the oldest is being recorded: it stays
    cap = one * 5 // 2
    assert room(sizes, a.name, cap) == {b.name: 0, c.name: one // 2}  # what the page was told would happen
    assert store.prune(cap) == [b.name]
    assert sorted(p.name for p in tmp_path.iterdir()) == [".live", a.name, c.name, "keep.txt"]
    assert store.prune(0) == [c.name]
    assert a.is_dir()


def test_prune_takes_an_old_file_session_and_its_thumbnails(tmp_path):
    store = Store(tmp_path)
    old = tmp_path / "2026-11-19_18-00-00.mp4"
    old.write_bytes(b"x" * 5000)
    (tmp_path / ".thumbs" / old.name).mkdir(parents=True)
    new = make_session(tmp_path)
    assert store.prune(folder_size(new)) == [old.name]
    assert not old.exists() and not (tmp_path / ".thumbs" / old.name).exists()


def test_monitor_choice(tmp_path, fakes):
    cfg = config(tmp_path, monitor="")
    fakes("hyprctl", "#!/bin/sh\necho '[{\"name\": \"DP-1\", \"focused\": false}, {\"name\": \"DP-2\", \"focused\": true}]'\n")
    assert monitor(cfg) == "DP-2"
    assert monitor(replace(cfg, monitor="HDMI-1")) == "HDMI-1"
    fakes("hyprctl", "#!/bin/sh\necho '[{\"name\": \"DP-3\", \"focused\": false}, {\"name\": \"DP-2\", \"focused\": true}]'\n")
    assert monitor(cfg) == "DP-3"
    fakes("hyprctl", "#!/bin/sh\nexit 1\n")
    assert monitor(cfg) == "DP-3"


def test_game_running_matches_the_process_name():
    mine = (Path("/proc") / str(os.getpid()) / "comm").read_text().strip()
    assert game_running(mine) and not game_running("NoSuchGame.exe")


# ---------- the command ----------

LOGGED = '#!/bin/sh\necho "$@" >> "$CALLS/$(basename "$0")"\n'
CLI = [sys.executable, "-m", "pepite"]


def test_desktop_uses_the_configured_service_without_opening_a_browser(desk, fakes):
    fakes("systemctl", "#!/bin/sh\nexit 0\n")
    fakes("xdg-open", LOGGED)
    fakes("pepite-desktop", '#!/bin/sh\necho "$PEPITE_PORT"\n')
    desk.start()
    assert desk.run([*CLI, "desktop"]).strip() == str(desk.port)
    assert not (fakes.calls / "xdg-open").exists()


def test_tag_hotkey_says_how_it_went(desk, fakes):
    fakes("systemctl", "#!/bin/sh\nexit 0\n")  # both services are running
    fakes("notify-send", LOGGED)
    start = float(int(time.time() - 20))
    d = make_session(desk.root, (6.0,) * 3, start=start, closed=False)
    (desk.root / ".live").write_text(d.name + "\n")
    desk.start()
    said = fakes.calls / "notify-send"

    desk.run([*CLI, "tag"])
    assert wait_for(said.exists) and said.read_text() == "-a Pépite -t 1500 -i bookmark-new Tagged (1 this session)\n"
    assert len((d / "tags").read_text().split()) == 1
    desk.run([*CLI, "split"])
    assert wait_for(lambda: "Part 2 started" in said.read_text())
    desk.run([*CLI, "split"])
    assert wait_for(lambda: "a new part just started" in said.read_text())


def test_hotkey_without_a_clip_desk(desk, fakes):
    fakes("systemctl", "#!/bin/sh\nexit 0\n")
    fakes("notify-send", LOGGED)
    desk.run([*CLI, "tag"])  # nothing listens on the port
    assert wait_for((fakes.calls / "notify-send").exists)
    assert "Pépite not answering" in (fakes.calls / "notify-send").read_text()


def test_autostart_starts_the_services_that_are_not_running(desk, fakes, monkeypatch):
    fakes("systemctl", '#!/bin/sh\n[ "$4" = pepite ]\n')  # Pépite runs, the recorder does not
    fakes("systemd-run", LOGGED)
    monkeypatch.setenv("GSR_MONITOR", "DP-9")
    monkeypatch.setenv("WAYLAND_DISPLAY", "wayland-1")
    desk.start()
    desk.run([*CLI, "autostart"])
    [call] = (fakes.calls / "systemd-run").read_text().splitlines()
    assert call.startswith("--user --unit=pepite-recorder --collect -q ")
    assert call.endswith(f"{sys.executable} -m pepite watch")
    for name in ("WAYLAND_DISPLAY", "PATH", "PEPITE_DIR", "PEPITE_PORT", "GSR_MONITOR"):
        assert f"-E {name} " in call, name

    (fakes.calls / "systemd-run").unlink()
    monkeypatch.setenv("PEPITE_HOST", "some-other-machine")
    desk.run([*CLI, "autostart"])
    assert not (fakes.calls / "systemd-run").exists()


def test_unknown_command_prints_usage(desk):
    r = subprocess.run([*CLI, "nope"], capture_output=True, text=True, env=desk.env())
    assert r.returncode == 1 and r.stderr.startswith("usage: pepite <command>")


def test_settings_from_before_the_rename_still_count():
    assert Config.from_env({"CLIPDESK_DIR": "/old"}).sessions == Path("/old")
    assert Config.from_env({"CLIPDESK_DIR": "/old", "PEPITE_DIR": "/new"}).sessions == Path("/new")


def test_default_sessions_follow_home_unless_the_old_folder_exists(tmp_path, monkeypatch):
    legacy = Path("/mnt/storage/wow-sessions")
    monkeypatch.setattr(Path, "is_dir", lambda path: False)
    env = {"HOME": str(tmp_path)}
    assert Config.from_env(env).sessions == tmp_path / "Videos/wow-sessions"
    assert Config.from_env(env).inbox == tmp_path / "Videos/pepite"

    monkeypatch.setattr(Path, "is_dir", lambda path: path == legacy)
    assert Config.from_env(env).sessions == legacy
    assert Config.from_env({**env, "CLIPDESK_DIR": "/old"}).sessions == Path("/old")


def test_finalize_drops_an_old_unfinished_keep_but_not_one_being_built(tmp_path):
    store = Store(tmp_path)
    old, fresh = tmp_path / ".keep-old", tmp_path / ".keep-fresh"
    for d in (old, fresh):
        d.mkdir()
        (d / "init.mp4").write_bytes(b"i")
    os.utime(old, (time.time() - 7200, time.time() - 7200))
    store.finalize()
    assert not old.exists() and fresh.is_dir()
