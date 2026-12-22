"""Clips and their local JSON sidecars. Marks use part seconds and events use clip seconds."""

import json
import logging
import os
import re
import stat
import subprocess
import tempfile
import threading
from collections.abc import Callable
from dataclasses import dataclass
from datetime import datetime
from math import isfinite
from pathlib import Path

from . import ffmpeg, gameplay
from .ffmpeg import Mode
from .store import NotFound, Part, Session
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
            if j.name.startswith(".") or j.name.endswith(".pepite.json"):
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
            if file == j.with_suffix(".mp4").name and regular_file_in(self.path, file, CLIP) is not None:
                meta.setdefault("mode", Mode.FAST.value)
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
            if any(os.path.lexists(path.with_suffix(ext)) for ext in (".json", ".pepite.json")):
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


@dataclass(frozen=True)
class Range:
    start: float
    end: float

    def session_times(self, session: Session, part: Part) -> tuple[float, float]:
        if not 0 <= self.start < self.end < float("inf"):
            raise ValueError("Choose valid start and end times.")
        if self.start >= part.duration:
            raise RuntimeError("that part of the session isn't recorded yet")
        if self.end > part.duration:
            raise ValueError("The clip extends beyond this part.")
        if self.end - self.start < 0.5:
            raise ValueError("the clip is shorter than half a second")
        clock = session.clock(part)
        return clock.session(self.start), clock.session(self.end)


def _origin(session: Session, src: Path) -> float:
    if session.kind != "hls":
        return 0.0
    # HLS segments begin at a video keyframe, but their first AAC packet can precede it.
    video, start = ffmpeg.video_times(src)
    return video - start


def preview(session: Session, part: Part, marks: Range) -> Range:
    a, b = marks.session_times(session, part)
    with session.footage(a, b) as (src, at):
        span = ffmpeg.copy_span(src, at + _origin(session, src), b - a)
    return Range(max(0.0, marks.start + span.start), min(part.duration, marks.start + span.end))


def clip_events(timelines: Timelines, session: Session, a: float, b: float, offset: float) -> list[dict]:
    events = timelines.events(session, a, b)
    for e in events:
        e["t"] = round(e["t"] + offset, 2)
    return events


def write(meta: dict, clip: Path) -> None:
    data = (json.dumps(meta, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
    clip.with_suffix(".json").write_bytes(data)


def export(inbox: Inbox, timelines: Timelines, session: Session, part: Part, marks: Range,
           label: str, note: str, mode: Mode) -> dict:
    a, b = marks.session_times(session, part)
    inbox.path.mkdir(parents=True, exist_ok=True)
    with session.footage(a, b) as (src, at), tempfile.TemporaryDirectory(dir=inbox.path, prefix=".export-") as tmp:
        video = Path(tmp) / "clip.mp4"
        offset = ffmpeg.cut(src, at, b - a, video, mode, _origin(session, src))
        dst = inbox.publish_clip(video, session.day, label)
    meta = {"file": dst.name, "session": session.name, "game": session.game, "part": part.index,
            "mode": mode.value, "offset": round(offset, 6), "start": round(marks.start, 6), "end": round(marks.end, 6),
            "session_time": round(a, 6), "note": note,
            "exported": datetime.now().isoformat(timespec="seconds")}
    try:
        meta["events"] = clip_events(timelines, session, a, b, meta["offset"])
    except Exception:  # a combat log problem never costs the clip
        pass
    write(meta, dst)
    if session.game == "wow":
        try:
            gameplay.publish(dst, session, timelines, meta["session_time"] - meta["offset"])
        except Exception:
            logging.getLogger(__name__).exception("Could not save gameplay for %s", dst.name)
    return meta


def retag(inbox: Inbox, session_for: Callable[[str], Session], timeline_for: Callable[[str], Timelines | None],
          *, companions: bool = False) -> None:
    """Backfill missing inbox moments or refresh the separate WoW companions."""
    for meta in inbox.clips():
        if companions and meta.get("game", "wow") != "wow":
            continue
        if not companions and "events" in meta:
            continue
        clip = inbox.path / meta["file"]
        try:
            session = session_for(str(meta.get("session", "")))
            game_id = session.game
            timelines = timeline_for(game_id)
            if timelines is None:
                raise RuntimeError(f"unknown game {game_id!r}")
            a = meta.get("session_time")
            if a is None:  # the first clips only say which part and where in it
                a = session.clock(session.part(int(meta.get("part", 0)))).session(meta["start"])
            mode = Mode(meta["mode"])
            offset = meta.get("offset", 0.0)
            if companions:
                if game_id != "wow":
                    continue
                if mode == Mode.FAST and "offset" not in meta:
                    raise ValueError("the original Fast copy offset is unknown")
                if not isfinite(a - offset):
                    raise ValueError("invalid clip origin")
                if gameplay.publish(clip, session, timelines, a - offset):
                    print(f"{clip.name}: saved gameplay")
                continue
            length = meta["end"] - meta["start"]
            if mode == Mode.FAST and "offset" not in meta:
                offset = max(0.0, (ffmpeg.duration(clip) or length) - length)
            if not isfinite(offset):
                raise ValueError("invalid clip offset")
            meta["events"] = clip_events(timelines, session, a, a + length, offset)
        except (NotFound, RuntimeError, OSError, KeyError, ValueError, TypeError, OverflowError,
                subprocess.SubprocessError, RecursionError) as e:
            print(f"{clip.name}: skipped ({e})")
            continue
        write(meta, clip)
        print(f"{clip.name}: {len(meta['events'])} events")
