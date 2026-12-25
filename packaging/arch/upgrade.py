"""Generate data with the installed Python release, then reopen a copy with the installed Rust editor."""

import json
import shutil
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

TESTS = Path(__file__).resolve().parents[2] / "tests"
sys.path.insert(0, str(TESTS))
import test_native as native  # noqa: E402


def legacy_desk(home):
    # These imports resolve to the previous pacman package. No editor service is needed.
    from pepite.config import Config
    from pepite.desk import Desk

    return Desk(Config.from_env(dict(HOME=str(home), PEPITE_DIR=str(home / "sessions"),
                                     PEPITE_INBOX=str(home / "inbox"), PEPITE_WOW=str(home / "wow"))))


def seed(home):
    from pepite.ffmpeg import Mode
    from pepite.games.wow.sync import Snapshot

    home.mkdir(mode=0o700)
    env = native.DeskEnv(home)
    desk = legacy_desk(home)
    source = env.root / "2025-06-14_12-00-00.mp4"
    subprocess.run([*native.MEDIA_COMMAND, "-t", "20", source], check=True, timeout=30)
    recording = desk.imports.add(source.name, source.stat().st_size, [source.read_bytes()])
    with (TESTS / "fixtures/wow-v22.txt").open("rb") as log:
        pair = Snapshot.parse(log).match(0, 2.5, recording.part(0).duration)
    desk.imports.save_sync(recording.name, pair, "none")
    clip = desk.export(recording.name, 0, 2, 12, "upgrade", "Legacy cut", Mode.EXACT)
    assert [event["who"] for event in clip["events"]] == ["Ash", "Ember"]
    assert (env.inbox / clip["file"]).with_suffix(".pepite.json").is_file()
    desk.studio.save_montage(dict(title="Legacy project", sequence=[dict(file=clip["file"], start=1, end=8)]))
    [project] = (env.inbox / "studio").glob("*/project.json")
    assert json.loads(project.read_text())["sequence"][0]["file"] == clip["file"]

    files = sorted(path.relative_to(home) for path in home.rglob("*") if path.is_file())
    with (home / "SHA256SUMS").open("x") as sums:
        subprocess.run(["sha256sum", *files], cwd=home, stdout=sums, check=True)


def reopen(home):
    # Export and render in a disposable copy so the originals can be checked again after rollback.
    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        desk = native.DeskEnv(root)
        shutil.copytree(home / "sessions", desk.root, dirs_exist_ok=True)
        shutil.copytree(home / "inbox", desk.inbox)
        [original] = native.inbox_metadata(desk)
        with native.clipper(desk, root, binary=native.INSTALLED) as (keys, _, _, _):
            # Use a different range. The editor recognizes the existing 2–12 s export.
            keys("Right", "i", "l", "o", "e", "ctrl+Return")
            [export] = native.wait_for("upgraded import export", lambda: set(native.inbox_metadata(desk)) - {original})
            meta = json.loads(export.read_text())
            assert meta["session"] == json.loads(original.read_text())["session"]
            assert [(e["who"], e["t"]) for e in meta["events"]] == [("Ash", 1.5), ("Ember", 7.5)]
            native.check_clip(desk.inbox, meta, 1, 11)

        with native.clipper(desk, root, video=False, binary=native.INSTALLED) as (keys, pixel, _, showing):
            native.wait_until(lambda: pixel(390))
            keys("ctrl+o")
            native.wait_until(lambda: showing("Studio") and pixel(450))
            keys("ctrl+Return")
            [render] = native.wait_for("project render", lambda: list(desk.inbox.glob("studio/*/renders/*.mp4")))
        duration = subprocess.check_output([
            "ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", render,
        ], timeout=10)
        assert abs(float(duration) - 7) < 0.12, duration
        print("Rendered the legacy project's seven-second cut", flush=True)


def rollback(home):
    state = legacy_desk(home).state()
    assert len(state["sessions"]) == 2 and any(s.get("sync") for s in state["sessions"])
    [clip] = state["clips"]
    [project] = state["projects"]
    assert project["clips"] == [clip["file"]]
    print("The Python package reopened both recordings, sync, clip and project", flush=True)


if __name__ == "__main__":
    actions = {"seed": seed, "reopen": reopen, "rollback": rollback}
    if not __debug__ or len(sys.argv) != 3 or sys.argv[1] not in actions:
        raise SystemExit("Run python -I packaging/arch/upgrade.py {seed|reopen|rollback} DATA_DIR with assertions enabled")
    home = Path(sys.argv[2]).resolve()
    actions[sys.argv[1]](home)
    subprocess.run(["sha256sum", "--strict", "--check", "SHA256SUMS"], cwd=home, check=True)
