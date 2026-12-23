"""Combat observations involving the local player. Unit GUIDs stay in the live parser."""

import csv
from bisect import bisect_left, insort_right
from math import ceil, isfinite
from typing import Iterator, NamedTuple

from ...clock import Clock

FLAGS = {301091: "Alliance", 301089: "Horde"}
ITEMS = {5024: (4984, "Skull of Impending Doom"), 23097: (18638, "Hyper-Radiant Flame Reflector"),
         13141: (10724, "Gnomish Rocket Boots")}
AURAS = {"SPELL_AURA_APPLIED", "SPELL_AURA_REMOVED", "SPELL_AURA_REFRESH", "SPELL_AURA_APPLIED_DOSE",
         "SPELL_AURA_REMOVED_DOSE"}
DAMAGE = {"SPELL_DAMAGE", "SPELL_PERIODIC_DAMAGE", "SWING_DAMAGE", "SWING_DAMAGE_LANDED", "RANGE_DAMAGE",
          "ENVIRONMENTAL_DAMAGE", "DAMAGE_SHIELD", "DAMAGE_SPLIT"}
HEALS = {"SPELL_HEAL", "SPELL_PERIODIC_HEAL"}
POWER = {"SPELL_ENERGIZE", "SPELL_PERIODIC_ENERGIZE", "SPELL_DRAIN", "SPELL_PERIODIC_DRAIN"}
MISSES = {"SPELL_MISSED", "SPELL_PERIODIC_MISSED", "RANGE_MISSED", "SWING_MISSED", "DAMAGE_SHIELD_MISSED"}
EXTRA_SPELL = {"SPELL_INTERRUPT": "interrupted", "SPELL_AURA_BROKEN_SPELL": "broken_by",
               "SPELL_DISPEL": "dispelled"}
EVENTS = AURAS | DAMAGE | HEALS | POWER | MISSES | EXTRA_SPELL.keys() | {
    "SPELL_CAST_START", "SPELL_CAST_SUCCESS", "SPELL_CAST_FAILED", "SPELL_AURA_BROKEN", "SPELL_ABSORBED",
    "UNIT_DIED", "PARTY_KILL"}
KINDS = {event: event.removeprefix("SPELL_").lower() for event in EVENTS}


class Fact(NamedTuple):
    at: float
    line: int
    player: str
    kind: str
    actor: str | None
    target: str | None
    spell_id: int | None
    spell: str | None
    fields: dict


class Evidence(NamedTuple):
    events: list[Fact]
    auras: list[Fact]


def valid_label(s: object) -> bool:
    return isinstance(s, str) and bool(s.strip()) and s.isprintable() and not s.startswith(
        ("Player-", "Creature-", "Pet-", "GameObject-", "/", "\\"))


def _impact(row: list[str], fields: dict, advanced: bool) -> None:
    kind = row[0]
    i = 9 if kind.startswith("SWING_") or kind == "ENVIRONMENTAL_DAMAGE" else 12
    if len(row) >= i + 19:
        side = "actor" if kind == "SPELL_CAST_SUCCESS" else "target"
        if advanced and row[i] == row[1 if side == "actor" else 5] and row[i] != "0000000000000000":
            fields[side + "_hp"] = int(row[i + 2])
            fields[side + "_max_hp"] = int(row[i + 3])
            if row[i + 10] == "0":
                fields[side + "_mana"] = int(row[i + 11])
                fields[side + "_max_mana"] = int(row[i + 12])
        if not advanced and kind != "SPELL_CAST_SUCCESS":
            raise ValueError
        i += 19
    if kind == "SPELL_CAST_SUCCESS":
        return
    if kind == "ENVIRONMENTAL_DAMAGE":
        fields["environment"] = row[i]
        i += 1
    if kind in POWER:
        amount = float(row[i])
        if not isfinite(amount) or amount < 0:
            raise ValueError
        fields.update(amount=amount, resource_id=int(row[i + 2]))
        return
    amount = int(row[i])
    if amount < 0:
        raise ValueError
    fields["amount"] = amount
    if kind in HEALS:
        fields.update(overheal=int(row[i + 2]), critical=row[i + 4] == "1")
    else:
        fields["critical"] = row[i + 7] == "1"
        if int(row[i + 6]):
            fields["absorbed"] = int(row[i + 6])
        if int(row[i + 2]) >= 0:
            fields["overkill"] = int(row[i + 2])


class Track:
    def __init__(self):
        self.evidence = Evidence([], [])
        self._active: dict[tuple[str, str, int], Fact] = {}
        self._names: dict[str, str] = {}
        self._player = ""
        self.advanced = False

    def close(self, at: float) -> None:
        for fact in self._active.values():
            fact.fields["end"] = at
        self._active.clear()

    def _name(self, guid: str, name: str) -> str | None:
        if name in ("", "nil") or guid == "0000000000000000":
            return None
        if guid.startswith("Player-"):
            name = name.partition("-")[0]
        if not valid_label(name):
            raise ValueError
        return self._names.setdefault(name, name)

    def _aura(self, row: list[str], fact: Fact) -> None:
        event, caster, recipient = row[0], row[1], row[5]
        if fact.spell_id in FLAGS:
            if fact.target != fact.player:
                return
            caster = ""
            fact = fact._replace(kind="flag_carry", actor=fact.player, target=None)
        key = caster, recipient, fact.spell_id
        if event in ("SPELL_AURA_APPLIED", "SPELL_AURA_REMOVED"):
            old = self._active.pop(key, None)
            if old:
                old.fields["end"] = fact.at
            if event == "SPELL_AURA_APPLIED":
                self._active[key] = fact
                self.evidence.auras.append(fact)
        elif key in self._active:
            stacks = int(row[13]) if event.endswith("_DOSE") else None
            if stacks is not None and stacks < 0:
                return
            self._active[key].fields.setdefault("changes", []).append((fact.at, stacks))

    def feed(self, at: float, line: int, body: bytes, mine: bool) -> None:
        row = next(csv.reader([body.decode("utf-8", "replace")]))
        event = row[0]
        if event not in KINDS or (event == "SWING_DAMAGE" and self.advanced):
            return  # Advanced logs report the same swing again with the victim's HP at landing.
        actor, target = self._name(row[1], row[2]), self._name(row[5], row[6])
        guid, player = (row[1], actor) if mine else (row[5], target)
        if not player or not guid.startswith("Player-"):
            return
        if guid != self._player:
            self.close(at)
            self._player = guid
        fields = {}
        kind = KINDS[event]
        spell_id = spell = None
        if event == "PARTY_KILL":
            if not mine or not row[5].startswith("Player-") or not target or target == player:
                return
            kind = "killing_blow"
        elif event == "UNIT_DIED":
            if target != player or row[9] == "1":
                return
            kind = "death"
            self.close(at)
        else:
            swing = event.startswith("SWING_") or (event == "SPELL_ABSORBED" and len(row) == 19)
            if swing:
                spell = "Melee"
            elif event != "ENVIRONMENTAL_DAMAGE":
                spell_id, spell = int(row[9]), row[10]
                if spell_id <= 0 or not valid_label(spell):
                    return
                spell = self._names.setdefault(spell, spell)
            if event in AURAS:
                if row[12] in ("BUFF", "DEBUFF"):
                    self._aura(row, Fact(at, line, player, row[12].lower(), actor, target, spell_id, spell, fields))
                return
            if event in MISSES or event == "SPELL_CAST_FAILED":
                fields["reason"] = row[9 if swing else 12]
                if event in MISSES:
                    kind = "missed"
            elif event in EXTRA_SPELL:
                key = EXTRA_SPELL[event]
                fields.update({key: row[13], key + "_id": int(row[12])})
            elif event == "SPELL_ABSORBED":
                i = 13 if swing else 16
                fields.update(shield=row[i + 1], shield_id=int(row[i]), absorbed=int(row[i + 3]))
            elif event in DAMAGE or event in HEALS or event in POWER or event == "SPELL_CAST_SUCCESS":
                _impact(row, fields, self.advanced)
                if event in DAMAGE and event != "SPELL_PERIODIC_DAMAGE":
                    kind = "damage"
            if any(not valid_label(v) if isinstance(v, str) else v < 0 for v in fields.values()):
                return
            if event in ("SPELL_AURA_BROKEN", "SPELL_AURA_BROKEN_SPELL"):
                # The breaker can differ from the original caster.
                keys = [k for k in self._active if k[1:] == (row[5], spell_id)]
                if len(keys) == 1:
                    self._active.pop(keys[0]).fields["end"] = at
        fact = Fact(at, line, player, kind, actor, target, spell_id, spell, fields)
        events = self.evidence.events
        if events and events[-1].at > at:
            insort_right(events, fact)
        else:
            events.append(fact)


def records(evidence: Evidence, prefix: str, clock: Clock, dur: float) -> Iterator[tuple[Fact, dict]]:
    """Project events and overlapping auras onto the half-open clip interval."""
    def base(fact: Fact) -> dict:
        row = {"id": f"{prefix}{fact.line}", "source": "log", "type": fact.kind}
        if fact.actor:
            row["actor"] = fact.actor
        if fact.target:
            row["target"] = fact.target
        if fact.spell:
            row["spell"] = fact.spell
        if fact.spell_id:
            row["spell_id"] = fact.spell_id
        return row

    t0, t1 = clock.wall(0), clock.wall(dur)
    lo = bisect_left(evidence.events, (t0,))
    hi = bisect_left(evidence.events, (t1,), lo)
    last_tick = (ceil(dur * 10000) - 1) / 10000
    participants = set()
    for fact in evidence.events[lo:hi]:
        participants.update((fact.actor, fact.target))
        t = min(round(clock.of_wall(fact.at), 4), last_tick)
        yield fact, {**base(fact), "t": t, **fact.fields}
    for fact in evidence.auras:
        until = fact.fields.get("end")
        if fact.at >= t1 or (until is not None and until <= t0):
            continue
        start = max(0, round(clock.of_wall(fact.at), 4))
        end = dur if until is None or until >= t1 else min(dur, round(clock.of_wall(until), 4))
        if end <= start:
            continue
        state = dict(base(fact), start=start, end=end)
        if fact.kind == "flag_carry":
            state["flag"] = FLAGS[fact.spell_id]
        if fact.at < t0:
            state["active_before_clip"] = True
            if prior := round(-clock.of_wall(fact.at), 4):
                state["prior_seconds"] = prior
        if until is None or until >= t1:
            state["open_at_end"] = True
        for at, stacks in fact.fields.get("changes", ()):
            t = round(clock.of_wall(at), 4)
            if t0 <= at and start <= t < end:
                change = {"t": t, "refresh": True} if stacks is None else {"t": t, "stacks": stacks}
                state.setdefault("changes", []).append(change)
        if (fact.kind == "buff" and state.get("active_before_clip") and state.get("open_at_end")
                and "changes" not in state):
            if fact.target != fact.player and fact.target not in participants:
                continue
            if fact.actor != fact.player and fact.actor not in participants:
                state.pop("actor", None)
        yield fact, state
