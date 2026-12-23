"""WoW's combat logs as the timeline the page draws, in the lanes and kinds games/wow/__init__.py declares.

Lanes: where (zone spans: world, bg, arena or instance; loading screens from Client.log, latest launch only,
drawn over them), bosses (pulls: killed, wipe or pulled), group (party names or raid size, from the unit flags
on every line), action (your damage and healing up, damage taken down, per second). Moments: killing blows,
deaths, honor kills, interrupts, big crits, mob kills, battleground and dungeon entries, boss kills.
"""

from __future__ import annotations

import re
import threading
from collections.abc import Iterator
from datetime import datetime
from hashlib import blake2s
from pathlib import Path
from typing import TYPE_CHECKING

from ...clock import Clock
from .addon import enrich
from .gameplay import ITEMS, records, valid_label
from .parse import Log, kind_of

if TYPE_CHECKING:
    from .finder import Query
    from .sync import Snapshot

LOGFILE = re.compile(r"^WoWCombatLog-(\d{6}_\d{6})\.txt$")
LOADING = re.compile(r"^(\d\d)/(\d\d) (\d\d):(\d\d):(\d\d\.\d+)\s+Loading Screen (Enable|Disable)")
MULTI_GAP = 10.0   # killing blows this close together make a double, triple...
BIG_SHARE = 0.03   # big hits: your top 3% crits in the window...
BIG_GAP = 20.0     # ...at most one per 20 s
GROUP_STEP = 60.0  # the group lane is worked out in steps this long
PULL = {True: "killed", False: "wipe", None: "pulled"}


class Window:
    def __init__(self, origin: float | Clock, dur: float):
        self.clock = origin if isinstance(origin, Clock) else Clock(origin)
        self.dur = dur
        self.t0 = self.clock.wall(0)
        self.t1 = self.clock.wall(dur)

    def rel(self, wall: float, offset: float = 0) -> float:
        return round(self.clock.of_wall(wall) + offset, 3)

    def duration(self, start: float, end: float) -> float:
        return self.clock.of_wall(end) - self.clock.of_wall(start)

    def clip(self, a: float, b: float) -> tuple[float, float] | None:
        """The part of wall-clock a..b that is inside the window, if any."""
        return (self.rel(max(a, self.t0)), self.rel(min(b, self.t1))) if b > self.t0 and a < self.t1 else None


def visits(logs: list[Log] | list[Snapshot]) -> list[tuple[float, float, str, str]]:
    """Zone spans, cut at logouts and at the end of each log."""
    marks = sorted([(at, 0, inst, name) for lg in logs for at, inst, name in lg.zones] +
                   [(a, 1, "", "") for lg in logs for a, _ in lg.breaks] +
                   [(lg.last_at, 1, "", "") for lg in logs if lg.last_at])
    spans, cur = [], None
    for at, is_break, inst, name in marks:
        if cur and (is_break or name != cur[2]):
            spans.append((cur[0], at, cur[2], cur[1]))
            cur = None
        if not is_break and cur is None:
            cur = (at, inst, name)
    return spans


def _location(logs: list[Log] | list[Snapshot], w: Window) -> list[dict]:
    out = []
    for a, b, name, inst in visits(logs):
        if (c := w.clip(a, b)) and c[1] - c[0] >= 3:  # shorter ones are hops through a loading screen
            out.append({"a": c[0], "b": c[1], "kind": kind_of(inst, name), "label": name})
    return out


def _fights(logs: list[Log] | list[Snapshot], w: Window) -> list[dict]:
    out = []
    for lg in logs:
        for a, b, boss, ok, *_ in lg.fights:
            if c := w.clip(a, b if b is not None else lg.last_at):
                out.append({"a": c[0], "b": c[1], "kind": PULL[ok], "label": boss})
    return sorted(out, key=lambda x: x["a"])


def _group(logs: list[Log], w: Window) -> list[dict]:
    """Who was with you, step by step, merged into spans with the same people."""
    intervals: dict[tuple[str, str], list] = {}
    for lg in logs:
        for key, ivs in lg.seen.items():
            intervals.setdefault(key, []).extend(ivs)
    out, prev = [], ""
    for i in range(int(w.dur // GROUP_STEP) + 1):
        a = w.clock.wall(i * GROUP_STEP)
        b = w.clock.wall(min(w.dur, (i + 1) * GROUP_STEP))
        here = {k for k, ivs in intervals.items() if any(x <= b and y >= a for x, y in ivs)}
        names = sorted({n for n, _ in here})
        raid = len(names)
        # who is in a raid's log range changes every minute, so a raid is one span with its largest count
        key = "raid" if raid > 5 else ", ".join(names)
        if key and key == prev:
            out[-1]["b"], out[-1]["raid"] = w.rel(b), max(out[-1]["raid"], raid)
        elif key:
            party = sorted(n for n, kind in here if kind == "party") if raid > 5 else names
            out.append({"a": w.rel(a), "b": w.rel(b), "party": party, "raid": raid})
        prev = key
    return [{"a": g["a"], "b": g["b"], "kind": "raid" if g["raid"] > 5 else "party",
             "label": f"Raid · up to {g['raid']} players" if g["raid"] > 5 else "Party: " + ", ".join(g["party"])}
            for g in out]


def _heat(logs: list[Log] | list[Snapshot], w: Window) -> dict:
    """Your output and the damage you took, per second of the window."""
    n = max(0, int(w.dur) + 1)
    out, taken = [0] * n, [0] * n
    for lg in logs:
        for src, dst in ((lg.out, out), (lg.inc, taken)):
            for sec, amount in src.items():
                i = int(w.clock.of_wall(sec))
                if 0 <= i < n:
                    dst[i] += amount
    return {"up": out, "down": taken}


def _moments(logs: list[Log] | list[Snapshot], w: Window, location: list[dict], fights: list[dict]) -> list[dict]:
    out, streak, last_kill = [], 0, None
    for e in sorted((e for lg in logs for e in lg.moments), key=lambda e: e["at"]):
        if e["kind"] == "kill":  # a streak can start before the window
            kill = w.clock.of_wall(e["at"])
            streak = streak + 1 if last_kill is not None and kill - last_kill <= MULTI_GAP else 1
            last_kill = kill
        if w.t0 <= e["at"] <= w.t1:
            x = {k: v for k, v in e.items() if k != "at"}
            x["t"] = w.rel(e["at"])
            if e["kind"] == "kill" and streak > 1:
                x["multi"] = streak
            out.append(x)
    crits = sorted((c for lg in logs for c in lg.crits if w.t0 <= c[0] <= w.t1), key=lambda c: -c[1])
    if len(crits) >= 20:
        big: list[tuple[float, int, str]] = []
        for at, amount, spell in crits[:max(1, int(len(crits) * BIG_SHARE))]:
            t = w.clock.of_wall(at)
            if all(abs(t - b[0]) > BIG_GAP for b in big):
                big.append((t, amount, spell))
        out += [{"t": round(at, 3), "kind": "big", "who": spell, "amount": amount} for at, amount, spell in big]
    out += [{"t": s["a"], "kind": "zone", "who": s["label"]} for s in location if s["kind"] != "world" and s["a"] > 0]
    out += [{"t": f["b"], "kind": "boss", "who": f["label"]}
            for f in fights if f["kind"] == "killed" and f["b"] < w.dur]
    return sorted(out, key=lambda m: m["t"])


def _gameplay(logs: list[Log] | list[Snapshot], w: Window) -> dict | None:
    events, states, players, items = [], [], {}, {}
    player, first = None, None
    for log in logs:
        if not log.evidence or log.last_at < w.t0:
            continue
        prefix = "log-"
        if isinstance(log, Log) and log.path:
            prefix += blake2s(log.path.name.encode(), digest_size=6).hexdigest() + "-"
        for fact, row in records(log.evidence, prefix, w.clock, w.dur):
            if player is None:
                player = fact.player
                players[player] = {}
            elif fact.player != player:
                return None
            if first is None or fact.at < first[0]:
                first = fact.at, log
            for role in ("actor", "target"):
                if role in row:
                    players.setdefault(row[role], {})
            spell = row.get("spell_id")
            if spell in ITEMS:
                item_id, name = ITEMS[spell]
                items[spell] = {"item_id": item_id, "name": name, "spell_id": spell, "source": "log"}
            (events if "t" in row else states).append(row)
    if first is None:
        return None
    context = {"players": players}
    at, log = first
    at = max(at, w.t0)
    since = max((b for _, b in log.breaks if b <= at), default=0)
    zone = next((z for z in reversed(log.zones) if since <= z[0] <= at), None)
    if zone and valid_label(zone[2]):
        _, inst, name = zone
        activity = kind_of(inst, name)
        context.update(zone=name, activity="battleground" if activity == "bg" else activity)
        if inst.isdecimal() and len(inst) <= 10:
            context["zone_id"] = int(inst)
    if items:
        context["items"] = list(items.values())
    source = {"kind": "combat_log", "scope": "Events and auras involving the player. Item names use spell ID lookups."}
    events.sort(key=lambda e: e["t"])
    states.sort(key=lambda s: s["start"])
    return {"player": player, "context": context, "sources": {"log": source}, "events": events, "states": states}


class CombatLogs:
    """Every combat log of one WoW install, kept up to date as WoW writes."""

    def __init__(self, wow: Path):
        self.wow = wow
        self._lock = threading.Lock()
        self._logs: dict[str, Log] = {}

    def folder(self) -> Path:
        """Logs is right inside the install folder or in a flavour folder (_retail_, _classic_, ...): the one
        written to last."""
        found = [d for d in [self.wow / "Logs", *self.wow.glob("_*_/Logs")] if d.is_dir()]
        return max(found, key=lambda d: d.stat().st_mtime, default=self.wow / "Logs")

    def _covering(self, folder: Path, w: Window) -> list[Log]:
        """Up-to-date logs that may cover the window: started before its end and still written after its start."""
        out = []
        for p in folder.glob("WoWCombatLog-*.txt") if folder.is_dir() else []:
            m = LOGFILE.match(p.name)
            try:
                if not m or datetime.strptime(m[1], "%m%d%y_%H%M%S").timestamp() > w.t1 or p.stat().st_mtime < w.t0:
                    continue
            except (ValueError, OSError):
                continue
            log = self._logs.get(str(p)) or self._logs.setdefault(str(p), Log(p))
            log.update()
            out.append(log)
        return out

    def find(self, t0: float | Clock, dur: float, query: Query) -> Iterator[dict]:
        w = Window(t0, dur)
        folder = self.folder()
        with self._lock:
            logs = sorted(self._covering(folder, w), key=lambda log: str(log.path))
            yield from query.find(logs, w)

    def gameplay(self, t0: float | Clock, dur: float) -> dict | None:
        w = Window(t0, dur)
        folder = self.folder()
        with self._lock:
            logs = self._covering(folder, w)
            data = _gameplay(sorted(logs, key=lambda log: str(log.path)), w)
        return enrich(folder.parent, w.clock, dur, data)

    def build(self, t0: float | Clock, dur: float) -> dict:
        w = Window(t0, dur)
        folder = self.folder()
        with self._lock:
            logs = self._covering(folder, w)
            location, fights = _location(logs, w), _fights(logs, w)
            loading = [{"a": c[0], "b": c[1], "kind": "loading"}
                       for a, b in _loading(folder, datetime.fromtimestamp(w.t0).year) if (c := w.clip(a, b))]
            return {"lanes": {"where": location + loading, "bosses": fights, "group": _group(logs, w),
                              "action": _heat(logs, w)},
                    "moments": _moments(logs, w, location, fights)}


def _loading(folder: Path, year: int) -> list[tuple[float, float]]:
    """Loading screens from Client.log. WoW rewrites it every launch, so only the latest launch has them,
    and its lines carry no year."""
    out: list[tuple[float, float]] = []
    start = None
    try:
        lines = (folder / "Client.log").read_text(errors="replace").splitlines()
    except OSError:
        return out
    for line in lines:
        m = LOADING.match(line)
        if not m:
            continue
        try:
            at = datetime(year, int(m[1]), int(m[2]), int(m[3]), int(m[4])).timestamp() + float(m[5])
        except ValueError:
            continue
        if m[6] == "Enable":
            start = start or at
        elif start is not None:
            out.append((start, at))
            start = None
    return out
