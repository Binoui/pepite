"""Read the optional Pépite addon's SavedVariables on demand after a UI reload or logout."""

import re
from collections.abc import Iterator
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import unquote

from ...clock import Clock


@dataclass(frozen=True)
class _Record:
    id: str
    at: float
    player: str
    zone_id: int | None
    zone: str
    fact: dict
    duration: float = 0

    def overlaps(self, dur: float) -> bool:
        if self.duration:
            return self.at > 0 and self.at - self.duration < dur
        return 0 <= self.at < dur and round(self.at, 4) < dur


_TOTALS = ("killing_blows", "deaths", "honorable_kills", "damage", "healing")
_TEAMS = ("Alliance", "Horde")
_MAX_SAVE_BYTES = 4 * 1024 * 1024
_ARRAY = re.compile(r"^[ \t]*PepiteEvents\s*=\s*\{(.*?)^[ \t]*}", re.M | re.S)
_LINE = re.compile(r'\s*(?:\[\d+\]\s*=\s*)?"([^"\\]*)"\s*,?\s*(?:--.*)?')


def _number(text: str) -> int:
    if not re.fullmatch(r"[0-9]{1,12}", text):
        raise ValueError
    return int(text)


def _name(text: str) -> str:
    if not text.isalpha() or len(text) > 24:
        raise ValueError
    return text


def _decode(line: str, clock: Clock) -> _Record | None:
    version, server, run, seq, ms, player, map_id, zone, kind, *fields = line.split("|")
    if version != "1":
        return None
    player = _name(player)
    zone_id = _number(map_id) if map_id else None
    zone = unquote(zone, errors="strict")
    if len(zone) > 100 or not zone.strip() or not zone.isprintable() or re.search(r"[/\\|]", zone):
        zone = ""
    anchor, elapsed = _number(server), _number(ms)
    uid = f"addon-{anchor}-{_number(run)}-{_number(seq)}"
    # Only the login timestamp follows the PC clock. Elapsed time keeps running across clock changes.
    at = round(clock.of_wall(anchor) + elapsed / 1000, 6)
    fact = {"source": "addon"}
    duration = 0
    match kind, fields:
        case "tag", [_]:
            fact.update(type=kind, actor=player)
        case "duel_win", [actor, target] if player in (actor, target) and actor != target:
            fact.update(type=kind, actor=_name(actor), target=_name(target))
        case "flag_capture", [actor, flag] if zone_id == 489 and flag in _TEAMS:
            fact.update(type=kind, actor=_name(actor), flag=flag)
        case "score_change", [team, before, after] if zone_id == 489 and team in _TEAMS:
            if not _number(before) < _number(after) <= 3:
                return None
            fact.update(type=kind, team=team, before=int(before), after=int(after))
        case "match", [span, result, *values] if zone_id and result in ("win", "loss"):
            span_ms = _number(span)
            if not 0 < span_ms <= elapsed:
                return None
            duration = span_ms / 1000
            fact["result"] = result
            fact.update((key, _number(v)) for key, v in zip(_TOTALS, values, strict=True) if v)
        case _:
            return None
    return _Record(uid, at, player, zone_id, zone, fact, duration)


def _records(path: Path, clock: Clock) -> Iterator[_Record]:
    try:
        if not path.is_file():
            return
        with path.open("rb") as f:
            raw = f.read(_MAX_SAVE_BYTES + 1)
        if len(raw) > _MAX_SAVE_BYTES:
            return
        array = _ARRAY.search(raw.decode("utf-8-sig"))
    except (OSError, UnicodeError):
        return
    if array:
        for line in array[1].splitlines():
            if match := _LINE.fullmatch(line):
                try:
                    record = _decode(match[1], clock)
                except ValueError:
                    continue
                if record:
                    yield record


def enrich(folder: Path, t0: float | Clock, dur: float, data: dict | None) -> dict | None:
    """Add observations for one player in the clip. Match totals apply only during the game."""
    if dur <= 0:
        return data
    clock = t0 if isinstance(t0, Clock) else Clock(t0)
    context = data["context"] if data else {}
    zone_id = context.get("zone_id")
    records = {}
    for path in sorted(folder.glob("WTF/Account/*/SavedVariables/Pepite.lua")):
        current = {}
        for record in _records(path, clock):
            if data and record.player != data["player"]:
                continue
            if zone_id is not None and record.zone_id is not None and zone_id != record.zone_id:
                continue
            if record.overlaps(dur):
                if record.id in current and current[record.id] != record:
                    return data
                current[record.id] = record
        if current:
            if records and current != records:
                return data
            records = current

    if len({r.player for r in records.values()}) != 1:
        return data
    player = next(iter(records.values())).player
    matches = [r for r in records.values() if r.duration]
    if len(matches) > 1:
        records = {key: r for key, r in records.items() if not r.duration}
        if not records:
            return data
    if not data:
        context = {"players": {player: {}}}
        data = {"player": player, "context": context, "events": [], "states": [], "sources": {}}

    zones = {(r.zone_id, r.zone) for r in records.values()}
    if len(zones) == 1:
        zone_id, zone = zones.pop()
        if zone_id is not None:
            context.setdefault("zone_id", zone_id)
        if zone:
            context.setdefault("zone", zone)
        if zone_id == 489 or len(matches) == 1:
            context.setdefault("activity", "battleground")
        elif any(r.fact["type"] == "duel_win" for r in records.values()):
            context["activity"] = "duel"
    if len(matches) == 1:
        context["match"] = matches[0].fact

    data["sources"]["addon"] = {
        "kind": "addon",
        "scope": "Player tags, duel and flag announcements, team scores and personal match totals when available.",
        "clock": "Login time plus elapsed milliseconds. Older saves can include a login clock error.",
    }
    existing = {event["id"] for event in data["events"]}
    for r in records.values():
        if r.duration or r.id in existing:
            continue
        for role in ("actor", "target"):
            if role in r.fact:
                context["players"].setdefault(r.fact[role], {})
        data["events"].append(dict(r.fact, id=r.id, t=round(r.at, 4)))
    data["events"].sort(key=lambda event: event["t"])
    return data
