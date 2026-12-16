"""Clips: cut from a session into the inbox, each with a .json beside it saying where it came from and
what happens in it.

Clip seconds are seconds into the exported file. The cut is a stream copy, which starts on the keyframe
before the start mark, so the file runs a little longer than asked and the extra is all at the front.
"""

import json
import os
import re
import stat
import subprocess
import tempfile
import threading
from collections.abc import Callable
from datetime import datetime
from pathlib import Path

from . import ffmpeg
from .store import NotFound, Part, Session, Store
from .timeline import Timelines

CLIP = re.compile(r"^(?!\.)[\w.-]+\.mp4$", re.ASCII)
MAX_FILENAME = 255


def regular_file_in(root: Path, name: str, pattern: re.Pattern[str]) -> Path | None:
    if not isinstance(name, str) or len(name) > MAX_FILENAME or not pattern.fullmatch(name):
        return None
    p = root / name
    try:
        st = p.lstat()
        if not stat.S_ISREG(st.st_mode):
            return None
        if p.resolve().parent != root.resolve():
            return None
    except OSError:
        return None
    return p


class Inbox:
    def __init__(self, path: Path):
        self.path = path
        self.poster_locks = [threading.Lock() for _ in range(3)]

    def clip(self, file: str) -> Path:
        p = regular_file_in(self.path, file, CLIP)
        if p is None:
            raise NotFound("no such clip")
        return p

    def show_in_folder(self, file: str) -> None:
        clip = self.clip(file).resolve()
        try:
            subprocess.run([
                "gdbus", "call", "--session", "--dest", "org.freedesktop.FileManager1",
                "--object-path", "/org/freedesktop/FileManager1",
                "--method", "org.freedesktop.FileManager1.ShowItems", json.dumps([clip.as_uri()]), "",
            ], check=True, timeout=5, capture_output=True)
        except (OSError, subprocess.SubprocessError) as e:
            raise RuntimeError(f"Could not open the file manager. Your clip is at {clip}") from e

    def clips(self) -> list[dict]:
        """Every clip's .json, newest first."""
        if not self.path.is_dir():
            return []
        root = self.path.resolve()
        entries: list[tuple[int, Path]] = []
        for j in self.path.glob("*.json"):
            if j.name.startswith("."):
                continue
            try:
                st = j.lstat()
                if not stat.S_ISREG(st.st_mode) or j.resolve().parent != root:
                    continue
                entries.append((st.st_mtime_ns, j))
            except OSError:
                continue
        out = []
        for _, j in sorted(entries, key=lambda x: x[0], reverse=True):
            try:
                meta = json.loads(j.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                continue
            file = meta.get("file") if isinstance(meta, dict) else None
            if isinstance(file, str) and regular_file_in(self.path, file, CLIP) is not None:
                out.append(meta)
        return out

    def poster(self, file: str) -> Path:
        clip = self.clip(file)
        folder = self.path / ".posters"
        out = folder / f"{clip.name}.jpg"
        with self.poster_locks[hash(file) % len(self.poster_locks)]:
            if folder.is_symlink() or out.is_symlink():
                raise NotFound("no such poster")
            if out.is_file() and out.stat().st_mtime_ns >= clip.stat().st_mtime_ns:
                return out
            folder.mkdir(exist_ok=True)
            with tempfile.TemporaryDirectory(dir=folder) as tmp:
                still = Path(tmp) / "still.jpg"
                ffmpeg.still(["-i", str(clip)], still)
                still.replace(out)
        return out

    def publish_clip(self, video: Path, day: str, label: str) -> Path:
        slug = re.sub(r"[^a-z0-9]+", "-", label.lower()).strip("-") or "clip"
        n = 1
        while True:
            path = self.path / f"{day}_{slug}-{n}.mp4"
            n += 1
            if os.path.lexists(path.with_suffix(".json")):
                continue
            try:
                path.touch(exist_ok=False)
            except FileExistsError:
                continue
            try:
                return video.replace(path)
            except OSError:
                path.unlink(missing_ok=True)
                raise


def clip_events(timelines: Timelines, session: Session, a: float, b: float, clip: Path) -> list[dict]:
    """The moments from session seconds a to b, in clip seconds."""
    lead = max(0.0, (ffmpeg.duration(clip) or (b - a)) - (b - a))
    events = timelines.events(session, a, b)
    for e in events:
        e["t"] = round(e["t"] + lead, 2)
    return events


def write(meta: dict, clip: Path) -> None:
    data = (json.dumps(meta, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
    clip.with_suffix(".json").write_bytes(data)


def export(inbox: Inbox, timelines: Timelines, session: Session, part: Part, start: float, end: float,
           label: str, note: str) -> dict:
    """Cut part seconds start..end into a new clip."""
    clock = session.clock(part)
    a, b = clock.session(start), clock.session(end)
    inbox.path.mkdir(parents=True, exist_ok=True)
    with session.footage(a, b) as (src, at), tempfile.TemporaryDirectory(dir=inbox.path, prefix=".export-") as tmp:
        video = Path(tmp) / "clip.mp4"
        ffmpeg.cut(src, at, b - a, video)
        dst = inbox.publish_clip(video, session.day, label)
    meta = {"file": dst.name, "session": session.name, "game": session.game, "part": part.index,
            "start": round(start, 3), "end": round(end, 3), "session_time": round(a, 3), "note": note,
            "exported": datetime.now().isoformat(timespec="seconds")}
    try:
        meta["events"] = clip_events(timelines, session, a, b, dst)
    except Exception:  # a combat log problem never costs the clip
        pass
    write(meta, dst)
    return meta


def retag(inbox: Inbox, store: Store, timeline_for: Callable[[str], Timelines | None]) -> None:
    """Add the game's moments to exported clips that don't have them yet."""
    for j in sorted(inbox.path.glob("*.json")):
        try:
            meta = json.loads(j.read_text())
        except (OSError, ValueError):
            continue
        clip = inbox.path / str(meta.get("file", ""))
        if "events" in meta or not clip.is_file():
            continue
        try:
            session = store.get(str(meta.get("session", "")))
            game_id = session.game
            timelines = timeline_for(game_id)
            if timelines is None:
                raise RuntimeError(f"unknown game {game_id!r}")
            a = meta.get("session_time")
            if a is None:  # the first clips only say which part and where in it
                a = session.clock(session.part(int(meta.get("part", 0)))).session(meta["start"])
            meta["events"] = clip_events(timelines, session, a, a + meta["end"] - meta["start"], clip)
        except (NotFound, RuntimeError, OSError, KeyError, ValueError) as e:
            print(f"{clip.name}: skipped ({e})")
            continue
        write(meta, clip)
        print(f"{clip.name}: {len(meta['events'])} events")
