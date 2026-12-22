"""The sessions folder: what the recorder writes and Pépite reads.

<root>/
  .live                     the name of the session being recorded, while there is one
  <start time>/             one session, named after the moment the recorder was started
    index.m3u8, init.mp4, seg00000.m4s ...   the recording, in pieces of about 6 s
    game                    the game id, or absent for older WoW sessions
    splits                  piece numbers at which a new part starts, one per line
    tags                    wall-clock times tagged with the hotkey, one per line
    events.jsonl            game events in wall-clock order, one JSON object per line
    keep                    JSON marker: never pruned while this file exists
    thumbs/00000.jpg        a thumbnail per piece, made when the page first asks for it
  <start time>.mp4          a session from the first version: one file, always one part
  .thumbs/<name>/           thumbnails of those

A session can be cut into parts. A split is only a mark, so the recording has no gap, and each part is
played and timed as if it were a session of its own.
"""

import json
import os
import re
import shutil
import stat
import tempfile
import threading
import time
from collections.abc import Collection, Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from datetime import datetime
from math import isfinite
from pathlib import Path
from statistics import median

from . import ffmpeg
from .clock import Clock, Step

NAME = r"\d{4}-\d\d-\d\d_\d\d-\d\d-\d\d"
SESSION = re.compile(rf"^{NAME}(\.mp4)?$")
PIECE = re.compile(r"^(init\.mp4|seg\d+\.m4s)$")
FILE_STEP = 6.0  # thumbnail spacing for single-file sessions, which have no pieces


def _valid_event(event: object) -> bool:
    if not isinstance(event, dict) or not isinstance(event.get("kind"), str):
        return False
    at = event.get("at")
    return type(at) in (int, float) and isfinite(at)


class NotFound(Exception):
    pass


@dataclass(frozen=True)
class Piece:
    start: float  # session seconds
    length: float
    file: str


@dataclass(frozen=True)
class Part:
    index: int
    first: int       # pieces [first, end) of the session
    end: int
    offset: float    # session seconds at which the part starts
    duration: float
    live: bool       # still being recorded


class Session:
    kind = ""
    live = False
    game = "wow"

    def __init__(self, store: "Store", name: str):
        self.store, self.name, self.path = store, name, store.root / name

    @property
    def day(self) -> str:
        return self.name[:10]

    @property
    def named_at(self) -> float:
        return datetime.strptime(self.name[:19], "%Y-%m-%d_%H-%M-%S").timestamp()

    @property
    def start(self) -> float:
        """Wall-clock time of the first frame."""
        return self.named_at

    def clock(self, part: Part | None = None) -> Clock:
        return Clock(self.start, part.offset if part else 0.0)

    def part(self, index: int) -> Part:
        parts = self.parts()
        if not 0 <= index < len(parts):
            raise NotFound("no such part")
        return parts[index]

    @property
    def kept(self) -> bool:
        return False

    def unkeep(self) -> None:
        pass

    def _files(self) -> list[Path]:
        return []

    def tags(self) -> list[float]:
        """Tagged moments, in session seconds."""
        return []

    def events(self) -> list[dict]:
        """The session's game events in wall-clock order."""
        return []

    def _thumb(self, out: Path, source: list[str]) -> Path:
        if not out.exists():
            out.parent.mkdir(parents=True, exist_ok=True)
            with self.store.thumb_slots:
                if not out.exists():
                    ffmpeg.still(source, out)
        return out


class HlsSession(Session):
    """A folder of pieces and a playlist that grows while the session is recorded."""

    kind = "hls"

    @property
    def game(self) -> str:
        try:
            game_id = (self.path / "game").read_text(encoding="utf-8").strip()
        except (OSError, ValueError):
            game_id = ""
        return game_id or super().game

    @property
    def live(self) -> bool:
        return self.name == self.store.live_name()

    @property
    def kept(self) -> bool:
        return (self.path / "keep").is_file()

    def unkeep(self) -> None:
        (self.path / "keep").unlink(missing_ok=True)

    def _files(self) -> list[Path]:
        return [f for f in self.path.rglob("*") if f.is_file()]

    def pieces(self) -> tuple[list[Piece], bool]:
        """Every finished piece in the playlist, and whether the playlist is closed."""
        playlist = self.path / "index.m3u8"
        try:
            st = playlist.stat()
        except FileNotFoundError:  # the recorder made the folder a moment ago
            return [], False
        key = (st.st_mtime, st.st_size)
        hit = self.store.pieces_cache.get(self.name)
        if hit and hit[0] == key:
            return hit[1]
        text = playlist.read_text()
        lines = text.splitlines()
        out, t = [], 0.0
        for i, line in enumerate(lines[:-1]):
            if line.startswith("#EXTINF:"):
                length = float(line[8:].split(",")[0])
                out.append(Piece(t, length, lines[i + 1].strip()))
                t += length
        res = (out, "#EXT-X-ENDLIST" in text)
        self.store.pieces_cache[self.name] = (key, res)
        return res

    def events(self) -> list[dict]:
        """Read complete records. An append can leave the last line unfinished."""
        path = self.path / "events.jsonl"
        cache = self.store.events_cache
        try:
            st = path.stat()
            key = (st.st_mtime_ns, st.st_size)
            hit = cache.get(self.name)
            if hit and hit[0] == key:
                return hit[1]
            lines = path.read_bytes().split(b"\n")
        except OSError:
            cache.pop(self.name, None)
            return []

        events = []
        for line in lines:
            if not line:
                continue
            try:
                event = json.loads(line)
                if _valid_event(event):
                    json.dumps(event, ensure_ascii=False).encode("utf-8")
                    events.append(event)
            except (ValueError, OverflowError, RecursionError):
                continue
        cache[self.name] = key, events
        return events

    def add_events(self, events: list[dict]) -> None:
        """Append game events to events.jsonl in one write. The recorder's collector is its only writer."""
        if not events:
            return
        if not all(map(_valid_event, events)):
            raise ValueError("events must have a kind and a finite time")
        lines = [json.dumps(event, ensure_ascii=False, separators=(",", ":"), allow_nan=False) for event in events]
        data = ("\n".join(lines) + "\n").encode("utf-8")
        fd = os.open(self.path / "events.jsonl", os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o644)
        try:
            written = os.write(fd, data)
            if written != len(data):
                os.ftruncate(fd, os.fstat(fd).st_size - written)
                raise OSError("short write to events.jsonl")
        finally:
            os.close(fd)

    @property
    def start(self) -> float:
        return self.clock().start

    def _origin(self, piece: Piece, named: float) -> float | None:
        """A finished piece's write time minus its playlist end estimates the session origin."""
        if not PIECE.fullmatch(piece.file) or piece.file == "init.mp4":
            return None
        try:
            st = (self.path / piece.file).stat(follow_symlinks=False)
        except OSError:
            return None
        origin = st.st_mtime - (piece.start + piece.length)
        if stat.S_ISREG(st.st_mode) and abs(origin - named) < 30:
            return origin
        return None

    def clock(self, part: Part | None = None) -> Clock:
        named = self.named_at
        offset = part.offset if part else 0.0
        try:
            pieces, _ = self.pieces()
        except OSError:
            return Clock(named, offset)
        start = self._origin(pieces[0], named) if pieces else None
        if start is None:
            return Clock(named, offset)
        if self.game != "wow":
            return Clock(start, offset)

        hit = self.store.clock_cache.get(self.name)
        first = 0
        steps: tuple[Step, ...] = ()
        if hit and hit[1].start == start:
            previous, clock = hit
            if previous is pieces:
                return Clock(start, offset, clock.steps)
            if len(previous) < len(pieces) and pieces[:len(previous)] == previous:
                # Only windows ending in a new piece can confirm another step.
                first = max(0, len(previous) - 5)
                steps = clock.steps

        steps += tuple(self._detect_steps(pieces, first, named))
        self.store.clock_cache[self.name] = pieces, Clock(start, steps=steps)
        return Clock(start, offset, steps)

    def _detect_steps(self, pieces: list[Piece], first: int, named: float) -> Iterator[Step]:
        """Require three stable origins on each side to rule out isolated write delays."""
        samples = []
        for i in range(first, len(pieces)):
            origin = self._origin(pieces[i], named)
            if origin is None:
                samples.clear()
                continue
            samples = samples[-5:] + [origin]
            if len(samples) < 6:
                continue
            before, after = samples[:3], samples[3:]
            if max(before) - min(before) > 0.1 or max(after) - min(after) > 0.1:
                continue
            delta = median(after) - median(before)
            piece = pieces[i - 2]
            if 0.25 <= abs(delta) < piece.length / 2:
                yield Step(piece.start, piece.start + piece.length, delta)

    def splits(self) -> list[int]:
        try:
            return sorted({int(x) for x in (self.path / "splits").read_text().split() if x.isdigit() and int(x) > 0})
        except OSError:
            return []

    def parts(self) -> list[Part]:
        pieces, closed = self.pieces()
        live = self.live
        bounds = [0] + [s for s in self.splits() if s < len(pieces) or live] + [len(pieces)]
        out: list[Part] = []
        for k in range(len(bounds) - 1):
            first, end = bounds[k], max(bounds[k], bounds[k + 1])
            is_live = live and not closed and k == len(bounds) - 2
            if end <= first and not is_live:
                continue
            if first < len(pieces):
                offset = pieces[first].start
            else:  # a part that was started on the piece still being written
                offset = pieces[-1].start + pieces[-1].length if pieces else 0.0
            out.append(Part(len(out), first, end, offset, sum(p.length for p in pieces[first:end]), is_live))
        return out

    def split(self) -> Part:
        """Start a new part at the piece being recorded right now, so it begins a few seconds before the press."""
        with self.store.split_lock:
            at = len(self.pieces()[0])
            old = self.splits()
            if at == 0 or (old and old[-1] >= at):
                raise RuntimeError("a new part just started")
            with (self.path / "splits").open("a") as f:
                f.write(f"{at}\n")
        return self.parts()[-1]

    def tags(self) -> list[float]:
        try:
            stamps = [float(x) for x in (self.path / "tags").read_text().split()]
        except (OSError, ValueError):
            return []
        clock = self.clock()
        return sorted(round(clock.of_wall(s), 3) for s in stamps)

    def tag(self, wall: float) -> None:
        with (self.path / "tags").open("a") as f:
            f.write(f"{wall:.3f}\n")

    def delete(self) -> None:
        shutil.rmtree(self.path)
        self.store.pieces_cache.pop(self.name, None)
        self.store.clock_cache.pop(self.name, None)
        self.store.events_cache.pop(self.name, None)

    def url(self, part: Part) -> str:
        return f"/s/{self.name}/part{part.index}.m3u8"

    def playlist(self, part: Part) -> str:
        pieces, _ = self.pieces()
        lines = ["#EXTM3U", "#EXT-X-VERSION:7",
                 f"#EXT-X-TARGETDURATION:{max([7] + [int(p.length) + 1 for p in pieces])}",
                 f"#EXT-X-MEDIA-SEQUENCE:{part.first}", "#EXT-X-PLAYLIST-TYPE:EVENT", "#EXT-X-INDEPENDENT-SEGMENTS",
                 '#EXT-X-MAP:URI="init.mp4"']
        for p in pieces[part.first:part.end]:
            lines += [f"#EXTINF:{p.length:.6f},", p.file]
        if not part.live:
            lines.append("#EXT-X-ENDLIST")
        return "\n".join(lines) + "\n"

    def thumb_times(self, part: Part) -> list[float]:
        """Where each thumbnail of the part sits, in part seconds: one per piece."""
        return [p.start - part.offset for p in self.pieces()[0][part.first:part.end]]

    def thumb(self, n: int) -> Path:
        piece = self.path / f"seg{n:05d}.m4s"
        if not piece.exists():
            raise FileNotFoundError(piece)
        return self._thumb(self.path / "thumbs" / f"{n:05d}.jpg", ["-i", f"concat:{self.path / 'init.mp4'}|{piece}"])

    @contextmanager
    def footage(self, a: float, b: float):
        """One file holding session seconds a..b, and where a is in it. Only the pieces the span needs are
        joined, so a cut lands on the 1 s keyframe before a instead of on a 6 s piece boundary."""
        use = [p for p in self.pieces()[0] if p.start + p.length > a and p.start < b]
        if not use or not all(PIECE.match(p.file) for p in use):
            raise RuntimeError("that part of the session isn't recorded yet")
        with tempfile.NamedTemporaryFile(dir=self.path, prefix=".export-", suffix=".mp4") as out:
            for f in ["init.mp4"] + [p.file for p in use]:
                out.write((self.path / f).read_bytes())
            out.flush()
            yield Path(out.name), a - use[0].start


class FileSession(Session):
    """A session from the first version of the recorder: a single .mp4."""

    kind = "mp4"

    def parts(self) -> list[Part]:
        return [Part(0, 0, 0, 0.0, ffmpeg.duration(self.path) or 0.0, False)]

    def _files(self) -> list[Path]:
        return [self.path] if self.path.is_file() else []

    def delete(self) -> None:
        self.path.unlink()
        shutil.rmtree(self.store.root / ".thumbs" / self.name, ignore_errors=True)

    def url(self, part: Part) -> str:
        return f"/s/{self.name}"

    def thumb_times(self, part: Part) -> list[float]:
        return [i * FILE_STEP for i in range(int(part.duration // FILE_STEP) + 1)]

    def thumb(self, n: int) -> Path:
        return self._thumb(self.store.root / ".thumbs" / self.name / f"{n:05d}.jpg",
                           ["-ss", f"{n * FILE_STEP:.3f}", "-i", str(self.path)])

    @contextmanager
    def footage(self, a: float, b: float):
        yield self.path, a


class Store:
    def __init__(self, root: Path):
        self.root = root
        self.pieces_cache: dict[str, tuple[tuple[float, int], tuple[list[Piece], bool]]] = {}
        self.clock_cache: dict[str, tuple[list[Piece], Clock]] = {}
        self.events_cache: dict[str, tuple[tuple[int, int], list[dict]]] = {}
        self.split_lock = threading.Lock()
        self.keep_lock = threading.Lock()
        self.thumb_slots = threading.Semaphore(3)

    def live_name(self) -> str:
        try:
            return (self.root / ".live").read_text().strip()
        except OSError:
            return ""

    def live(self) -> HlsSession:
        name = self.live_name()
        if not name or not (self.root / name).is_dir():
            raise RuntimeError("nothing is recording")
        return HlsSession(self, name)

    def get(self, name: str) -> HlsSession | FileSession:
        if SESSION.match(name):
            p = self.root / name
            if (p / "index.m3u8").is_file():
                return HlsSession(self, name)
            if p.suffix == ".mp4" and p.is_file():
                return FileSession(self, name)
        raise NotFound("no such session")

    def sessions(self) -> list[HlsSession | FileSession]:
        """Newest first."""
        out = []
        for p in sorted(self.root.iterdir(), key=lambda p: p.name, reverse=True) if self.root.exists() else []:
            try:
                out.append(self.get(p.name))
            except NotFound:
                pass
        return out


    # ---------- the recorder's side ----------

    def begin(self, game: str) -> HlsSession:
        """A new session folder, named after now, and marked as the one being recorded."""
        name = datetime.now().strftime("%Y-%m-%d_%H-%M-%S")
        path = self.root / name
        path.mkdir(parents=True, exist_ok=True)
        (path / "game").write_text(game + "\n", encoding="utf-8")
        (self.root / ".live").write_text(name + "\n")
        return HlsSession(self, name)

    def end(self) -> None:
        (self.root / ".live").unlink(missing_ok=True)

    def finalize(self) -> list[str]:
        """Close the playlists of sessions that ended without the recorder doing it (crash, power cut) and
        drop session folders that never got a piece or a kept range that was never finished. Returns the names
        it closed."""
        live, closed = self.live_name(), []
        for d in sorted(self.root.iterdir()):
            if d.is_dir() and d.name.startswith(".keep-"):
                if time.time() - d.stat().st_mtime > 3600:  # the page may be building it right now
                    shutil.rmtree(d, ignore_errors=True)
                continue
            if not d.is_dir() or not SESSION.match(d.name) or d.name == live:
                continue
            playlist = d / "index.m3u8"
            if playlist.is_file():
                text = playlist.read_text()
                if "#EXT-X-ENDLIST" not in text:
                    playlist.write_text(text + ("" if text.endswith("\n") or not text else "\n") + "#EXT-X-ENDLIST\n")
                    closed.append(d.name)
            elif not any(d.glob("seg*.m4s")):
                shutil.rmtree(d)
        return closed

    def sizes(self, sessions: list[HlsSession | FileSession] | None = None) -> dict[str, int]:
        """Bytes owned by each session, counting each inode once. Kept sessions claim shared inodes first,
        then the live session, then newer sessions (which outlive older ones during pruning)."""
        if sessions is None:
            sessions = self.sessions()
        live = self.live_name()
        kept = sorted((s for s in sessions if s.kept), key=lambda s: s.name)
        living = [s for s in sessions if not s.kept and s.name == live]
        rest = sorted((s for s in sessions if not s.kept and s.name != live), key=lambda s: s.name, reverse=True)
        seen: set[tuple[int, int]] = set()
        out: dict[str, int] = {}
        for s in [*kept, *living, *rest]:
            total = 0
            for f in s._files():
                try:
                    st = f.stat()
                except OSError:
                    continue
                ino = (st.st_dev, st.st_ino)
                if ino not in seen:
                    seen.add(ino)
                    total += st.st_size
            out[s.name] = total
        return out

    def keep(self, session: Session, a: float, b: float, *, part: Part | None = None) -> HlsSession:
        """Keep session seconds a..b as a new, unprunable HLS session whose pieces are hardlinked."""
        if not isinstance(session, HlsSession):
            raise RuntimeError("old single-file sessions cannot be kept")
        use = [p for p in session.pieces()[0] if p.start + p.length > a and p.start < b] if b > a else []
        if not use or not all(PIECE.match(p.file) for p in use):
            raise RuntimeError("that part of the session isn't recorded yet")
        clock = session.clock()
        wall_start = clock.wall(use[0].start)
        wall_end = clock.wall(use[-1].start + use[-1].length)
        tmp = Path(tempfile.mkdtemp(prefix=".keep-", dir=self.root))
        try:
            os.link(session.path / "init.mp4", tmp / "init.mp4")
            lines = ["#EXTM3U", "#EXT-X-VERSION:7",
                     f"#EXT-X-TARGETDURATION:{max([7] + [int(p.length) + 1 for p in use])}",
                     "#EXT-X-MEDIA-SEQUENCE:0", "#EXT-X-PLAYLIST-TYPE:EVENT", "#EXT-X-INDEPENDENT-SEGMENTS",
                     '#EXT-X-MAP:URI="init.mp4"']
            for i, p in enumerate(use):
                dst_file = f"seg{i:05d}.m4s"
                os.link(session.path / p.file, tmp / dst_file)
                lines += [f"#EXTINF:{p.length:.6f},", dst_file]
            lines.append("#EXT-X-ENDLIST")
            (tmp / "index.m3u8").write_text("\n".join(lines) + "\n", encoding="utf-8")

            game_file = session.path / "game"
            if game_file.is_file():
                (tmp / "game").write_bytes(game_file.read_bytes())

            tags_file = session.path / "tags"
            if tags_file.is_file():
                try:
                    stamps = [float(x) for x in tags_file.read_text().split()]
                except (OSError, ValueError):
                    stamps = []
                in_span = [s for s in stamps if wall_start <= s <= wall_end]
                if in_span:
                    (tmp / "tags").write_text("".join(f"{s:.3f}\n" for s in in_span), encoding="utf-8")

            events = [e for e in session.events() if e["at"] <= wall_end]
            if events:
                data = "\n".join(json.dumps(e, ensure_ascii=False, separators=(",", ":"), allow_nan=False)
                                 for e in events) + "\n"
                (tmp / "events.jsonl").write_text(data, encoding="utf-8")

            offset = part.offset if part else 0.0
            meta = {"from": session.name, "part": part.index if part else 0,
                    "start": round(a - offset, 3), "end": round(b - offset, 3),
                    "kept": datetime.now().isoformat(timespec="seconds")}
            (tmp / "keep").write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")

            with self.keep_lock:
                ts = round(wall_start)
                while True:
                    name = datetime.fromtimestamp(ts).strftime("%Y-%m-%d_%H-%M-%S")
                    if not (self.root / name).exists():
                        tmp.rename(self.root / name)
                        break
                    ts += 1
        except BaseException:
            shutil.rmtree(tmp, ignore_errors=True)
            raise
        return HlsSession(self, name)

    def prune(self, cap: int) -> list[str]:
        """Delete the oldest unkept sessions until the folder fits the cap; never the live or kept ones.
        Returns their names. room() below tells the page the same thing ahead of time."""
        live, gone = self.live_name(), []
        sessions = sorted(self.sessions(), key=lambda x: x.name)
        sizes = self.sizes(sessions)
        total = sum(sizes.values())
        for x in sessions:
            if total <= cap:
                break
            if x.name != live and not x.kept:
                x.delete()
                total -= sizes[x.name]
                gone.append(x.name)
        return gone


def room(sizes: dict[str, int], live: str, cap: int, kept: Collection[str] = ()) -> dict[str, int]:
    """How many more bytes can be recorded before each session is deleted. The oldest goes first when the
    folder passes the cap, never the live or kept ones; names sort by age."""
    used = sum(sizes.values())
    out, older = {}, 0
    for name in sorted(sizes):
        if name != live and name not in kept:
            out[name] = max(0, cap - used + older)
            older += sizes[name]
    return out
