"""One chosen combat log, aligned to an imported video's elapsed clock."""

import uuid
from collections.abc import Iterable, Iterator
from dataclasses import dataclass
from datetime import datetime, timezone
from math import isfinite

from . import GAME
from .finder import Query
from .gameplay import FLAGS, Evidence, Fact, valid_label
from .parse import Log
from .timeline import Window, _fights, _gameplay, _heat, _location, _moments

MAX_LINE = 65536
MIN_TIME = datetime.min.replace(tzinfo=timezone.utc).timestamp()
MAX_TIME = datetime.max.replace(tzinfo=timezone.utc).timestamp()
MOMENT_FIELDS = {"kill": {"who"}, "hk": {"who"}, "mob": {"who"}, "boss": {"who"},
                 "interrupt": {"who", "spell"}, "death": set()}
EVENT_FIELDS = {
    "death": set(), "killing_blow": set(), "cast_start": set(), "cast_success": set(), "aura_broken": set(),
    "missed": {"reason"}, "cast_failed": {"reason"}, "interrupt": {"interrupted", "interrupted_id"},
    "aura_broken_spell": {"broken_by", "broken_by_id"}, "dispel": {"dispelled", "dispelled_id"},
    "absorbed": {"shield", "shield_id", "absorbed"},
    "damage": {"amount", "critical"}, "periodic_damage": {"amount", "critical"},
    "heal": {"amount", "critical", "overheal"}, "periodic_heal": {"amount", "critical", "overheal"},
    **{kind: {"amount", "resource_id"} for kind in ("energize", "periodic_energize", "drain", "periodic_drain")},
}


def _time(t: object) -> bool:
    return type(t) in (float, int) and MIN_TIME <= t < MAX_TIME


def _event_fields(kind: str, fields: dict) -> None:
    required = EVENT_FIELDS.get(kind)
    if required is None or not required <= fields.keys():
        raise ValueError
    optional = set()
    if kind == "cast_success":
        optional = {"actor_hp", "actor_max_hp", "actor_mana", "actor_max_mana"}
    elif "amount" in required:
        optional = {"target_hp", "target_max_hp", "target_mana", "target_max_mana"}
        if kind in ("damage", "periodic_damage"):
            optional.update(("overkill", "absorbed", "environment"))
    if not fields.keys() <= required | optional:
        raise ValueError
    for key, value in fields.items():
        if key in ("reason", "interrupted", "broken_by", "dispelled", "shield", "environment"):
            valid = valid_label(value)
        elif key == "critical":
            valid = type(value) is bool
        elif key == "amount":
            valid = type(value) in (int, float) and isfinite(value) and value >= 0
        else:
            valid = type(value) is int and value >= 0
        if not valid:
            raise ValueError


def _restore_evidence(data) -> Evidence:
    lines = set()

    def unpack(raw) -> Fact:
        if not isinstance(raw, (list, tuple)) or len(raw) != len(Fact._fields):
            raise ValueError
        at, line, player, kind, actor, target, spell_id, spell, fields = raw
        if not (_time(at) and type(line) is int and line > 0 and line not in lines and valid_label(player)
                and player in (actor, target) and all(v is None or valid_label(v) for v in (actor, target, spell))
                and (spell_id is None or (type(spell_id) is int and spell_id > 0 and spell))
                and isinstance(kind, str) and isinstance(fields, dict)):
            raise ValueError
        lines.add(line)
        return Fact(*raw)

    if not isinstance(data, (list, tuple)) or len(data) != 2 or not all(isinstance(s, list) for s in data):
        raise ValueError
    events, auras = data
    result = Evidence([], [])
    for raw in events:
        event = unpack(raw)
        _event_fields(event.kind, event.fields)
        if result.events and event[:2] <= result.events[-1][:2]:
            raise ValueError
        if event.kind == "killing_blow":
            if event.actor != event.player or not event.target or event.target == event.player:
                raise ValueError
        elif event.kind == "death":
            if event.target != event.player:
                raise ValueError
        elif event.spell_id is None and not (
                event.spell == "Melee" and event.kind in ("damage", "missed", "absorbed")
                or "environment" in event.fields):
            raise ValueError
        result.events.append(event)
    for raw in auras:
        aura = unpack(raw)
        fields = aura.fields
        if (aura.kind not in ("buff", "debuff", "flag_carry") or not aura.spell_id
                or aura.kind == "flag_carry" and (aura.spell_id not in FLAGS or aura.actor != aura.player)
                or fields.keys() - {"end", "changes"}):
            raise ValueError
        end = fields.get("end", MAX_TIME)
        if "end" in fields and (not _time(end) or end < aura.at):
            raise ValueError
        previous = aura.at
        if "changes" in fields and not isinstance(fields["changes"], list):
            raise ValueError
        for t, stacks in fields.get("changes", ()):
            if not (_time(t) and previous <= t <= end and (stacks is None or type(stacks) is int and stacks >= 0)):
                raise ValueError
            previous = t
        result.auras.append(aura)
    return result


@dataclass(frozen=True)
class Snapshot:
    moments: tuple[dict, ...]
    crits: tuple[tuple[float, int, str], ...]
    zones: tuple[tuple[float, str, str], ...]
    breaks: tuple[tuple[float, float], ...]
    fights: tuple[tuple[float, float | None, str, bool | None], ...]
    last_at: float
    out: dict[int, int]
    inc: dict[int, int]
    evidence: Evidence | None = None

    @classmethod
    def parse(cls, lines: Iterable[bytes]) -> "Snapshot":
        log = Log()
        for line in lines:
            if len(line) > MAX_LINE:
                raise ValueError("This line is too long for a WoW combat log.")
            log.feed(line)
        for _, end, boss, ok, _ in log.fights:
            if ok:
                log.moments.append({"at": end, "kind": "boss", "who": boss})
        if not log.moments:
            raise ValueError("No matching events found. Choose a WoW combat log with kills, deaths or interrupts.")
        log.moments.sort(key=lambda m: m["at"])
        return cls(tuple(log.moments), tuple(log.crits), tuple(log.zones), tuple(log.breaks),
                   tuple((a, b, boss, ok) for a, b, boss, ok, _ in log.fights), log.last_at, log.out, log.inc,
                   log.evidence)

    @classmethod
    def restore(cls, data: dict) -> "Snapshot":
        def activity(series: dict) -> dict[int, int]:
            if not isinstance(series, dict) or not all(type(v) is int and v >= 0 for v in series.values()):
                raise ValueError
            values = {int(k): v for k, v in series.items()}
            if not all(_time(t) for t in values):
                raise ValueError
            return values

        moments = tuple(data["moments"])
        for m in moments:
            fields = MOMENT_FIELDS[m["kind"]]
            if (not _time(m["at"]) or set(m) != fields | {"at", "kind"}
                    or not all(isinstance(m[k], str) for k in fields)):
                raise ValueError
        crits, zones, breaks, fights = (tuple(map(tuple, data[k])) for k in ("crits", "zones", "breaks", "fights"))
        if not (_time(data["last_at"])
                and all(_time(t) and type(n) is int and n > 0 and isinstance(s, str) for t, n, s in crits)
                and all(_time(t) and isinstance(i, str) and isinstance(s, str) for t, i, s in zones)
                and all(_time(a) and _time(b) for a, b in breaks)
                and all(_time(a) and isinstance(s, str) and ((b is None and ok is None) or
                        (_time(b) and type(ok) is bool)) for a, b, s, ok in fights)):
            raise ValueError
        evidence = _restore_evidence(data["evidence"]) if data.get("evidence") is not None else None
        return cls(moments, crits, zones, breaks, fights, data["last_at"],
                   activity(data["out"]), activity(data["inc"]), evidence)

    def choice(self, index: int) -> dict:
        moment = self.moments[index]
        stamp = datetime.fromtimestamp(moment["at"], timezone.utc)
        return {"index": index, "clock": stamp.strftime("%Y-%m-%d %H:%M:%S.%f")[:-3],
                "text": GAME.moment[moment["kind"]].says(moment)}

    def choices(self) -> list[dict]:
        return [self.choice(i) for i in range(len(self.moments))]

    def match(self, index: int, video_t: float, duration: float, revision: str | None = None) -> "Pair":
        if type(index) is not int or not 0 <= index < len(self.moments):
            raise ValueError("Choose an event from the log.")
        if type(video_t) not in (int, float) or not 0 <= video_t <= duration:
            raise ValueError("Choose a frame within the recording.")
        return Pair(self, index, video_t, revision or uuid.uuid4().hex)


@dataclass(frozen=True)
class Pair:
    snapshot: Snapshot
    index: int
    video_t: float
    revision: str

    def info(self) -> dict:
        event = self.snapshot.choice(self.index)
        return {"anchor": f"{event['clock']} · {event['text']}", "video_t": self.video_t, "revision": self.revision}

    def _window(self, elapsed: float, duration: float) -> Window:
        origin = self.snapshot.moments[self.index]["at"] - self.video_t
        return Window(origin + elapsed, duration)

    def find(self, elapsed: float, duration: float, query: Query) -> Iterator[dict]:
        return query.find([self.snapshot], self._window(elapsed, duration))

    def gameplay(self, elapsed: float, duration: float) -> dict | None:
        return _gameplay([self.snapshot], self._window(elapsed, duration))

    def build(self, elapsed: float, duration: float) -> dict:
        w = self._window(elapsed, duration)
        logs = [self.snapshot]
        location = _location(logs, w)
        return {"lanes": {"where": location, "bosses": _fights(logs, w), "action": _heat(logs, w)},
                "moments": _moments(logs, w, location, [])}
