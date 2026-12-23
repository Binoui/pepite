"""The game's timeline lined up with a recording, in the lanes, words and order its tables give."""

import time
from collections.abc import Iterator
from dataclasses import replace

from .clock import Clock
from .config import Config
from .games import TAG, EventTimeline, Game, Heat, Kind, Spans
from .games.wow.finder import Query
from .games.wow.timeline import CombatLogs
from .imports import ImportedRecording
from .store import Part, Session

SUMMARY_TTL = 60.0  # a part's summary is rebuilt at most this often
LIVE_TTL = 15.0     # ...and this often while it is being recorded


class Timelines:
    """One game's timelines: /api/timeline, the session list's summaries and the moments in exported clips.

    Without a game (a session whose game file names no registered game) every timeline is empty and has no lanes.
    """

    def __init__(self, game: Game | None = None, cfg: Config | None = None):
        self.game = game
        source = game.timeline if game else None
        self.builder = source if isinstance(source, EventTimeline) or source is None else source(cfg)
        self._summaries: dict[tuple[str, int], tuple[float, int, str | None, dict]] = {}

    def _build(self, session: Session, clock: Clock, dur: float) -> dict:
        if isinstance(self.builder, CombatLogs) and not isinstance(session, ImportedRecording):
            return self.builder.build(clock, dur)
        t0 = clock.wall(0)
        if isinstance(session, ImportedRecording) and session.pair:
            return session.pair.build(t0, dur)
        if isinstance(self.builder, EventTimeline):
            return self.builder.build(session.events(), t0, dur)
        return self.builder.build(t0, dur) if self.builder else {"lanes": {}, "moments": []}

    def find(self, session: Session, part: Part, query: Query) -> Iterator[dict]:
        if isinstance(session, ImportedRecording):
            if session.pair:
                yield from session.pair.find(part.offset, part.duration, query)
        elif isinstance(self.builder, CombatLogs):
            yield from self.builder.find(session.clock(part), part.duration, query)

    def gameplay(self, session: Session, start: float, duration: float) -> dict | None:
        """Return player evidence in seconds from the start of this recording window."""
        if isinstance(session, ImportedRecording):
            return session.pair.gameplay(start, duration) if session.pair else None
        if not isinstance(self.builder, CombatLogs):
            return None

        data = self.builder.gameplay(replace(session.clock(), offset=start), duration)
        if data:
            for i, t in enumerate(session.tags()):
                at = round(t - start, 6)
                if 0 <= at < duration:
                    data["sources"]["desktop"] = {"kind": "player", "scope": "Desktop tags"}
                    data["events"].append({"id": f"desktop-{i}", "source": "desktop", "type": "tag",
                                           "t": at, "actor": data["player"]})
            data["events"].sort(key=lambda event: event["t"])
        return data

    def of_part(self, session: Session, part: Part) -> dict:
        """One part's timeline for the page, in part seconds: every lane the game declares, in its order and
        empty or not, the moments worded, and your tags."""
        clock = session.clock(part)
        built = self._build(session, clock, part.duration)
        end = float("inf") if part.live else part.duration
        return {"game": session.game, "lanes": [_lane(lane, built["lanes"]) for lane in self._lanes()],
                "moments": [self._moment(m) for m in built["moments"]],
                "tags": [t for t in (round(clock.of_session(s), 3) for s in session.tags()) if 0 <= t <= end]}

    def _lanes(self) -> tuple[Spans | Heat, ...]:
        return self.game.lanes if self.game else ()

    def _moment(self, m: dict) -> dict:
        out = {"t": m["t"], "kind": m["kind"], "text": self.game.moment[m["kind"]].says(m)}
        if "multi" in m:
            out["multi"] = m["multi"]
        return out

    def events(self, session: Session, a: float, b: float) -> list[dict]:
        """The game's moments and your tags from session seconds a to b, with t in seconds from a."""
        a, b = round(a, 6), round(b, 6)
        evs = []
        for part in session.parts():
            if round(part.offset, 6) >= b or round(part.offset + part.duration, 6) <= a:
                continue
            clock = session.clock(part)
            selected = []
            for m in self._build(session, clock, part.duration)["moments"]:
                t = round(clock.session(m["t"]), 6)
                if not a <= t <= b:
                    continue
                event = {**m, "t": round(t - a, 3)}
                if m["t"] != 0 or event not in evs:
                    selected.append(event)
            evs.extend(selected)
        evs += [{"t": round(t - a, 3), "kind": "tag"} for t in session.tags() if a <= t <= b]
        return sorted(evs, key=lambda e: e["t"])

    def summary(self, session: Session, part: Part) -> dict:
        """What a part holds, for the session list: the places you went and how many of each counted kind."""
        key, now = (session.name, part.index), time.time()
        hit = self._summaries.get(key)
        revision = session.pair.revision if isinstance(session, ImportedRecording) and session.pair else None
        ttl = LIVE_TTL if part.live else SUMMARY_TTL
        if hit and hit[1:3] == (int(part.duration), revision) and now - hit[0] < ttl:
            return hit[3]
        try:
            built = self._build(session, session.clock(part), part.duration)
        except Exception:  # a log problem never costs the list
            return {}
        out = {"places": self._places(built["lanes"]), "counts": self._counts(built["moments"])}
        self._summaries[key] = (now, int(part.duration), revision, out)
        return out

    def _places(self, lanes: dict) -> list[dict]:
        """The places lane's spans by label in first-seen order; minor ones only when there is no other, and then
        the two you spent the longest in."""
        lane = next((lane for lane in self._lanes() if isinstance(lane, Spans) and lane.places), None)
        if not lane:
            return []
        kinds = {k.id: k for k in lane.kinds}
        spans = [x for x in lanes.get(lane.id, []) if x.get("label") and not kinds[x["kind"]].over]
        seen: dict[str, int] = {}
        for x in spans:
            if not kinds[x["kind"]].minor:
                seen[x["label"]] = seen.get(x["label"], 0) + 1
        if not seen:
            spent: dict[str, float] = {}
            for x in spans:
                spent[x["label"]] = spent.get(x["label"], 0.0) + x["b"] - x["a"]
            seen = {name: 1 for name in sorted(spent, key=lambda name: -spent[name])[:2]}
        return [{"name": lane.places.short.get(name, name), "n": n} for name, n in seen.items()]

    def _counts(self, moments: list[dict]) -> list[dict]:
        out = []
        for k in self._counted():
            out += _count(sum(m["kind"] == k.id for m in moments), k.chip.one, k.chip.many)
            if k.multi:
                streaks = sum(m["kind"] == k.id and m.get("multi") == 2 for m in moments)
                out += _count(streaks, k.multi.one, k.multi.many)
        return out

    def _counted(self) -> list[Kind]:
        return [k for k in self.game.kinds if k != TAG and k.chip and k.chip.counted] if self.game else []

    def headline(self, events: list[dict]) -> list[dict]:
        """A clip's count of the game's first counted kind, for its line in the session list."""
        k = next(iter(self._counted()), None)
        return _count(sum(e.get("kind") == k.id for e in events), k.chip.one, k.chip.many) if k else []


def _lane(lane: Spans | Heat, built: dict) -> dict:
    data = built.get(lane.id)
    if isinstance(lane, Heat):
        return {"id": lane.id, "up": data["up"] if data else [], "down": data["down"] if data else []}
    kinds = {k.id: k for k in lane.kinds}
    return {"id": lane.id, "spans": [{"a": x["a"], "b": x["b"], "kind": x["kind"], "label": x.get("label", ""),
                                      "tip": kinds[x["kind"]].says(x)} for x in data or []]}


def _count(n: int, one: str, many: str) -> list[dict]:
    return [{"n": n, "one": one, "many": many}] if n else []
