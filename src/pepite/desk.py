"""What the page can ask for, as plain data. server.py puts HTTP around it."""

import threading
import time
from collections.abc import Iterator
from dataclasses import asdict
from itertools import islice

from . import export, store
from .config import Config
from .games import GAMES
from .games.wow.finder import Query
from .handoff import Handoff
from .imports import IMPORT, ImportedRecording, Imports
from .store import Part, Session
from .studio import Studio
from .timeline import Timelines

PAGE_SIZE = 25


def _part(p: Part) -> dict:
    d = asdict(p)
    d["part"] = d.pop("index")
    return d


class Desk:
    def __init__(self, cfg: Config):
        self.cfg = cfg
        self.store = store.Store(cfg.sessions)
        self.inbox = export.Inbox(cfg.inbox)
        self.imports = Imports(cfg.inbox / ".imports")
        self.studio = Studio(self.inbox)
        self.handoff = Handoff(self.studio, self.inbox, cfg.t3_project)
        self.timelines = {game_id: Timelines(game, cfg) for game_id, game in GAMES.items()}
        self.empty_timeline = Timelines()
        self.preview_slots = threading.BoundedSemaphore(2)

    def session(self, name: str) -> Session:
        return self.imports.get(name) if IMPORT.fullmatch(name) else self.store.get(name)

    def _timeline_for(self, game_id: str) -> Timelines:
        return self.timelines.get(game_id, self.empty_timeline)

    def _session(self, s: Session, size: int) -> dict:
        game_id = s.game
        game = GAMES.get(game_id)
        timeline = self._timeline_for(game_id)
        parts, tags = s.parts(), s.tags()
        out = []
        for i, p in enumerate(parts):
            end = parts[i + 1].offset if i + 1 < len(parts) else float("inf")
            out.append({**_part(p), "tags": sum(p.offset <= t < end for t in tags),
                        "summary": timeline.summary(s, p)})
        return {"name": s.name, "kind": s.kind, "live": s.live, "kept": s.kept, "size": size,
                "game": {"id": game_id, "title": game.title if game else game_id},
                "duration": sum(p.duration for p in parts), "parts": out, "tags": len(tags)}

    def state(self) -> dict:
        """Everything the sidebar lists: sessions with their parts, clips, and how full the disk is."""
        live = self.store.live_name()
        raw = self.store.sessions()
        sizes = self.store.sizes(raw)
        kept = {s.name for s in raw if s.kept}
        sessions = [self._session(s, sizes[s.name]) for s in raw]
        for name, left in store.room(sizes, live, self.cfg.cap, kept).items():
            next(s for s in sessions if s["name"] == name)["room"] = left
        # bytes per hour of play, from the sessions long enough to tell
        long = [s for s in sessions if s["duration"] > 600]
        rate = sum(s["size"] for s in long) / sum(s["duration"] for s in long) * 3600 if long else None
        for recording in self.imports.sessions():
            try:
                row = self._session(recording, recording.path.stat().st_size)
            except FileNotFoundError:
                continue
            if not recording.pair:
                row["game"]["title"] = "Imported"
            row.update(recording.info())
            sessions.append(row)
        sessions.sort(key=lambda row: row["name"], reverse=True)
        return {"sessions": sessions, "clips": [self._clip(c) for c in self.inbox.clips()],
                "projects": self.studio.projects(), "exact_cut": True,
                "inbox": str(self.inbox.path), "live": live,
                "disk": {"used": sum(sizes.values()), "kept": sum(sizes[n] for n in kept),
                         "cap": self.cfg.cap, "rate": rate}}

    def _clip(self, meta: dict) -> dict:
        """A clip's .json and what it holds, in its game's words. A clip that names no game was cut before games
        were recorded, from a session of the store's default game."""
        game = meta.get("game", Session.game)
        events = meta.get("events")
        counts = []
        if isinstance(game, str) and isinstance(events, list):
            counts = self._timeline_for(game).headline([event for event in events if isinstance(event, dict)])
        return {**meta, "summary": {"places": [], "counts": counts}}

    def games(self) -> dict:
        """Every registered game's title and the tables the page draws its timeline from, by id."""
        return {game_id: game.tables() for game_id, game in GAMES.items()}

    def part(self, name: str, index: int) -> dict:
        """What the player needs for one part: where to load it from, where its thumbnails sit, where the
        part sits in its session (offset) and the wall-clock time of its first frame (t0, for clock labels)."""
        s = self.session(name)
        p = s.part(index)
        out = {"url": s.url(p), "first": p.first, "starts": s.thumb_times(p), "duration": p.duration,
               "live": p.live, "offset": p.offset, "t0": s.clock(p).wall(0)}
        if isinstance(s, ImportedRecording):
            out.update(s.info())
        return out

    def timeline(self, name: str, index: int) -> dict:
        s = self.session(name)
        return self._timeline_for(s.game).of_part(s, s.part(index))

    def find(self, request: dict) -> dict:
        query = Query.parse(request)
        page = list(islice(self._plays(query), query.offset, query.offset + PAGE_SIZE + 1))
        return {"results": page[:PAGE_SIZE], "more": len(page) > PAGE_SIZE}

    def _plays(self, query: Query) -> Iterator[dict]:
        sessions = self.store.sessions() + self.imports.sessions()
        for session in sorted(sessions, key=lambda s: s.name, reverse=True):
            if (query.date and session.day != query.date) or session.game != query.game:
                continue
            revision = session.pair.revision if isinstance(session, ImportedRecording) and session.pair else None
            try:
                parts = session.parts()
            except FileNotFoundError:
                continue
            for part in parts:
                if part.duration < 0.5:
                    continue
                for play in self.timelines[query.game].find(session, part, query):
                    yield {"name": session.name, "part": part.index, "revision": revision, **play}

    def split(self) -> dict:
        s = self.store.live()
        return {"name": s.name, "part": s.split().index}

    def tag(self) -> dict:
        """Tag the moment that is being recorded right now."""
        s = self.store.live()
        now = time.time()
        s.tag(now)
        t = s.clock().of_wall(now)
        parts = s.parts()
        part = max([p for p in parts if p.offset <= t] or parts[:1], key=lambda p: p.offset, default=None)
        index, offset = (part.index, part.offset) if part else (0, 0.0)
        return {"name": s.name, "part": index, "t": round(t - offset, 3), "count": len(s.tags())}

    def preview(self, name: str, index: int, start: float, end: float) -> dict:
        s = self.session(name)
        if not self.preview_slots.acquire(blocking=False):
            raise RuntimeError("Other previews are still running. Try again in a moment.")
        try:
            return asdict(export.preview(s, s.part(index), export.Range(start, end)))
        finally:
            self.preview_slots.release()

    def export(self, name: str, index: int, start: float, end: float, label: str, note: str,
               mode: export.Mode = export.Mode.FAST) -> dict:
        s = self.session(name)
        marks = export.Range(start, end)
        return export.export(self.inbox, self._timeline_for(s.game), s, s.part(index), marks, label, note, mode)

    def keep(self, name: str, index: int, start: float, end: float) -> dict:
        s = self.store.get(name)
        p = s.part(index)
        clock = s.clock(p)
        kept = self.store.keep(s, clock.session(start), clock.session(end), part=p)
        return {"name": kept.name, "part": 0, "duration": sum(x.duration for x in kept.parts())}

    def unkeep(self, name: str) -> dict:
        s = self.store.get(name)
        s.unkeep()
        return {"name": s.name, "kept": s.kept}

    def retag(self, *, companions: bool = False) -> None:
        export.retag(self.inbox, self.session, self.timelines.get, companions=companions)
