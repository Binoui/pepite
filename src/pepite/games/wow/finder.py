"""Find plays in one part on its combat log clock. Only the results use video seconds."""

from __future__ import annotations

from bisect import bisect_left, bisect_right
from collections.abc import Iterator
from dataclasses import dataclass, fields
from datetime import date
from heapq import merge
from operator import attrgetter, itemgetter
from typing import TYPE_CHECKING

from . import MULTI, SHORT_ZONES
from .gameplay import FLAGS, ITEMS, Fact
from .parse import Log
from .timeline import MULTI_GAP, Window, visits

if TYPE_CHECKING:
    from .sync import Snapshot

STREAKS = {"double": 2, "triple": 3}
ACTIONS = {"any", "kill", *STREAKS, "interrupt", "death", "flag", "cast"}
ZONES = {short.casefold(): name.casefold() for name, short in SHORT_ZONES.items()}


@dataclass(frozen=True)
class Play:
    at: float
    first: float
    last: float
    reason: str


@dataclass(frozen=True)
class Query:
    game: str = "wow"
    action: str = "any"
    zone: str = ""
    opponent: str = ""
    spell: str = ""
    boss: str = ""
    date: str = ""
    offset: int = 0

    @classmethod
    def parse(cls, raw: dict) -> Query:
        if raw.keys() - {f.name for f in fields(cls)}:
            raise ValueError("Unknown search filter.")
        offset = raw.get("offset", 0)
        if type(offset) is not int or not 0 <= offset < 2**31:
            raise ValueError("Invalid search offset.")
        text = {}
        for key in raw.keys() - {"offset"}:
            value = raw[key]
            if not isinstance(value, str) or len(value) > 128 or not value.isprintable():
                raise ValueError("Search filters must be text of at most 128 characters.")
            text[key] = value.strip().casefold()
        zone = text.get("zone", "")
        text["zone"] = ZONES.get(zone, zone)
        query = cls(offset=offset, **text)
        if query.game != "wow" or query.action not in ACTIONS:
            raise ValueError("Choose a supported WoW play.")
        if query.date and date.fromisoformat(query.date).isoformat() != query.date:
            raise ValueError("Choose a date in YYYY-MM-DD format.")
        if query.opponent and query.action in ("death", "flag"):
            raise ValueError("This play has no known opponent.")
        if query.spell and query.action in ("death", "kill", *STREAKS):
            raise ValueError("This play has no known spell.")
        return query

    def find(self, logs: list[Log] | list[Snapshot], window: Window) -> Iterator[dict]:
        for log in logs:
            if log.last_at < window.t0:
                continue
            if self.action == "any" and not (self.spell or self.opponent):
                plays = merge(self._points(log, window), self._carries(log, window), self._places(log, window),
                              key=attrgetter("at"))
            elif self.action in STREAKS:
                plays = self._streaks(log, window)
            elif self.action == "flag":
                plays = self._carries(log, window)
            else:
                plays = self._points(log, window)
            for play in plays:
                _, zone, boss = _context(log, play.at)
                if self.zone not in zone.casefold() or self.boss not in boss.casefold():
                    continue
                yield {"t": window.rel(play.at), "start": max(0, window.rel(play.first, -15)),
                       "end": min(window.dur, window.rel(play.last, 5)),
                       "reason": play.reason, "zone": zone, "boss": boss}

    def _spell(self, event: Fact) -> bool:
        if not self.spell or self.spell in (event.spell or "").casefold():
            return True
        if event.spell_id and self.spell == str(event.spell_id):
            return True
        item = ITEMS.get(event.spell_id)
        if item and (self.spell == str(item[0]) or self.spell in item[1].casefold()):
            return True
        return event.kind == "interrupt" and (
            self.spell in event.fields["interrupted"].casefold() or self.spell == str(event.fields["interrupted_id"]))

    def _points(self, log: Log | Snapshot, w: Window) -> Iterator[Play]:
        for event in _events(log, w.t0, w.t1):
            mine = event.actor == event.player
            other = event.target if mine else event.actor
            if self.opponent and (not other or other == event.player or self.opponent not in other.casefold()):
                continue
            if not self._spell(event):
                continue
            if event.kind == "killing_blow" and self.action in ("any", "kill"):
                reason = f"Killed {event.target}"
            elif event.kind == "death" and self.action in ("any", "death"):
                reason = "You died"
            elif event.kind == "interrupt" and mine and self.action in ("any", "interrupt"):
                target = f"{other}'s " if other else ""
                reason = f"Interrupted {target}{event.fields['interrupted']} with {event.spell}"
            elif event.kind == "cast_success" and mine and self.action in ("any", "cast"):
                if self.action == "any" and not (self.opponent or self.spell):
                    continue
                target = f" on {other}" if other and other != event.player else ""
                reason = f"Used {_ability(event)}{target}"
            elif self.action == "any" and (self.opponent or self.spell) and event.kind in ("damage", "heal", "missed"):
                ability = event.spell or event.fields.get("environment", "Damage")
                reason = f"{event.actor or 'Environment'} → {event.target or 'Unknown'} · {ability} · {event.kind}"
            else:
                continue
            yield Play(event.at, event.at, event.at, reason)

    def _streaks(self, log: Log | Snapshot, w: Window) -> Iterator[Play]:
        for hits in _groups(log, w):
            if len(hits) < STREAKS[self.action] or not any(self.opponent in hit.target.casefold() for hit in hits):
                continue
            first, last = hits[0].at, hits[-1].at
            title = MULTI.get(len(hits), f"{len(hits)} kills")
            names = ", ".join(hit.target for hit in hits)
            yield Play(last, first, last, f"{title} · {names} in {w.duration(first, last):.3f} s")

    def _carries(self, log: Log | Snapshot, w: Window) -> Iterator[Play]:
        if not log.evidence:
            return
        for aura in log.evidence.auras:
            if aura.kind != "flag_carry":
                continue
            start = max(aura.at, w.t0)
            end = min(aura.fields.get("end", w.t1), w.t1)
            if end <= start:
                continue
            focus = start
            observed = min(end, log.last_at)
            reason = f"{FLAGS[aura.spell_id]} flag carry · {w.duration(start, observed):.3f} s observed"
            if self.spell:
                use = next((e for e in _events(log, start, end) if e.kind == "cast_success"
                            and e.actor == e.player == aura.player and self._spell(e)), None)
                if not use:
                    continue
                focus = use.at
                reason += f" · Used {_ability(use)}"
            yield Play(focus, start, observed, reason)

    def _places(self, log: Log | Snapshot, w: Window) -> Iterator[Play]:
        if self.boss:
            for start, end, boss, *_ in log.fights:
                stop = end if end is not None else log.last_at
                if start < w.t1 and stop > w.t0:
                    at = max(start, w.t0)
                    yield Play(at, at, stop, f"Encounter with {boss}")
        elif self.zone:
            for start, end, zone, _ in visits([log]):
                if start < w.t1 and end > w.t0:
                    at = max(start, w.t0)
                    reason = f"Entered {zone}" if start >= w.t0 else f"In {zone}"
                    yield Play(at, at, at, reason)


def _events(log: Log | Snapshot, start: float, end: float) -> Iterator[Fact]:
    if not log.evidence:
        return
    events = log.evidence.events
    lo = bisect_left(events, (start,))
    for i in range(lo, bisect_left(events, (end,), lo)):
        yield events[i]


def _ability(event: Fact) -> str:
    item = ITEMS.get(event.spell_id)
    return f"{item[1]} ({event.spell})" if item else event.spell


def _groups(log: Log | Snapshot, w: Window) -> Iterator[list[Fact]]:
    streak = []
    for event in _events(log, w.t0, w.t1):
        kill = event.kind == "killing_blow"
        if streak and (event.kind == "death" or event.player != streak[-1].player
                       or w.duration(streak[-1].at, event.at) > MULTI_GAP
                       or kill and _context(log, event.at)[0] > streak[0].at):
            yield streak
            streak = []
        if kill and all(hit.target != event.target for hit in streak):
            streak.append(event)
    if streak:
        yield streak


def _context(log: Log | Snapshot, at: float) -> tuple[float, str, str]:
    login = bisect_right(log.breaks, at, key=itemgetter(1))
    since = log.breaks[login - 1][1] if login else 0
    zone = boss = ""
    visit = bisect_right(log.zones, at, key=itemgetter(0)) - 1
    if visit >= 0 and log.zones[visit][0] >= since:
        while visit and log.zones[visit - 1][0] >= since and log.zones[visit - 1][1:] == log.zones[visit][1:]:
            visit -= 1
        since, _, zone = log.zones[visit]
    fight = bisect_right(log.fights, at, key=itemgetter(0))
    if fight:
        start, end, name, *_ = log.fights[fight - 1]
        if start >= since and (end is None or at < end):
            boss = name
    return since, zone, boss
