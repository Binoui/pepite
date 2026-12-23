"""One WoW combat log file, read as WoW writes it.

A file is parsed once and then only for what WoW appends. Everything kept is in wall-clock epoch seconds
(the log is written in local time); timeline.py cuts windows out of it.
"""

import csv
import os
from datetime import datetime, timezone
from pathlib import Path

from .gameplay import Track

CONTINENTS = {"0", "1"}
BGS = {"Alterac Valley", "Warsong Gulch", "Arathi Basin", "Eye of the Storm", "Strand of the Ancients",
       "Isle of Conquest", "Darkspear Islands"}
ARENAS = {"Ruins of Lordaeron", "The Ring of Valor", "Dalaran Sewers", "Tol'viron Arena"}
MINE, PARTY, RAID, HOSTILE, PLAYER = 0x1, 0x2, 0x4, 0x40, 0x400  # unit flags
SELF = MINE | PLAYER
DAMAGE = {b"SPELL_DAMAGE", b"SPELL_PERIODIC_DAMAGE", b"SWING_DAMAGE", b"RANGE_DAMAGE", b"ENVIRONMENTAL_DAMAGE"}
HEAL = {b"SPELL_HEAL", b"SPELL_PERIODIC_HEAL"}
GROUP_GAP = 300.0  # a group member unseen this long has left (or wandered off)

_names: dict[bytes, str] = {}


def _flags(b: bytes) -> int:
    try:
        return int(b, 16)
    except ValueError:
        return 0


def _name(b: bytes) -> str:
    return b.strip(b'"').decode("utf-8", "replace")


def _short(b: bytes) -> str:
    """'"Elara-Nightshade-PvP-EU"' -> 'Elara'. Only for players: NPC names stay whole."""
    return _name(b).split("-")[0]


def kind_of(inst: str, name: str) -> str:
    if name in BGS:
        return "bg"
    if name in ARENAS or "Arena" in name:
        return "arena"
    return "world" if inst in CONTINENTS else "instance"


class Log:
    """Read a live file in local time or feed uploaded lines on the log's own clock."""

    def __init__(self, path: Path | None = None):
        self.path, self.pos = path, 0
        self._stat: os.stat_result | None = None
        self._last_line = b""
        self._line = 0
        self._track = Track()
        self.evidence = self._track.evidence
        self.moments: list[dict] = []                    # {"at", "kind", "who"?, "spell"?}
        self.crits: list[tuple[float, int, str]] = []    # your crits: (at, amount, spell)
        self.out: dict[int, int] = {}                    # epoch second -> your damage + effective healing
        self.inc: dict[int, int] = {}                    # epoch second -> damage you took
        self.zones: list[tuple[float, str, str]] = []    # (at, instance id, name)
        self.breaks: list[tuple[float, float]] = []      # logouts/reloads: (last line before, next login)
        self.fights: list[list] = []                     # [start, end|None, boss, ok|None, encounter id]
        self.seen: dict[tuple[str, str], list[list[float]]] = {}  # (name, "party"|"raid") -> [[first, last]]
        self.last_at = 0.0
        self._head, self._base = b"", 0.0
        self._kb: dict[bytes, float] = {}                # GUIDs you landed the killing blow on

    def update(self) -> None:
        if self.path is None:
            return
        try:
            current = self.path.stat()
            previous = self._stat
            if previous is not None:
                same = os.path.samestat(previous, current)
                if same and current.st_size == previous.st_size and current.st_mtime_ns == previous.st_mtime_ns:
                    return
                if not same or current.st_size <= previous.st_size:
                    self.__init__(self.path)
            with self.path.open("rb") as f:
                f.seek(self.pos - len(self._last_line))
                if f.read(len(self._last_line)) != self._last_line:
                    self.__init__(self.path)
                    f.seek(0)
                while self.pos < current.st_size:
                    line = f.readline(current.st_size - self.pos)
                    if not line.endswith(b"\n"):
                        break  # WoW is still writing this line
                    self._last_line = line
                    self.pos += len(line)
                    self.feed(line)
            if os.path.samestat(current, self.path.stat()):
                self._stat = current
                return
        except OSError:
            pass
        self.__init__(self.path)

    def feed(self, line: bytes) -> None:
        self._line += 1
        try:
            self._feed(line)
        except (ValueError, IndexError, OverflowError, OSError):
            pass

    def _at(self, stamp: bytes) -> float:
        i = stamp.rfind(b".")
        head, frac = stamp[:i], stamp[i + 1:]
        if i <= 0 or not frac.isdigit() or len(frac) > 9:
            raise ValueError
        if head != self._head:
            dt = datetime.strptime(head.decode(), "%m/%d/%Y %H:%M:%S")
            if self.path is None:
                dt = dt.replace(tzinfo=timezone.utc)
            self._base = dt.timestamp()
            self._head = head
        return self._base + int(frac) / 10 ** len(frac)

    def _see(self, name: bytes, flags: int, at: float) -> None:
        short = _names.get(name) or _names.setdefault(name, _short(name))
        key = (short, "party" if flags & PARTY else "raid")
        iv = self.seen.get(key)
        if iv is None:
            self.seen[key] = [[at, at]]
        elif at - iv[-1][1] <= GROUP_GAP:
            iv[-1][1] = at
        else:
            iv.append([at, at])

    def _feed(self, line: bytes) -> None:
        stamp, _, body = line.rstrip(b"\r\n").partition(b"  ")
        if not body:
            return
        at = self._at(stamp)
        f = body.split(b",", 9)
        ev = f[0]
        if ev == b"COMBAT_LOG_VERSION":
            if self.last_at:
                self.breaks.append((self.last_at, at))
                self._track.close(self.last_at)
            self._track.advanced = f[1:4] == [b"22", b"ADVANCED_LOG_ENABLED", b"1"]
            self.last_at = at
            return
        self.last_at = at
        if ev == b"ZONE_CHANGE":
            name = _name(f[2])
            if name != "UNKNOWN AREA":
                inst = f[1].decode()
                if self.zones and inst != self.zones[-1][1]:
                    self._track.close(at)
                self.zones.append((at, inst, name))
            return
        if ev == b"ENCOUNTER_START":
            self.fights.append([at, None, _name(f[2]), None, f[1]])
            return
        if ev == b"ENCOUNTER_END":
            for fi in reversed(self.fights):
                if fi[4] == f[1] and fi[1] is None:
                    fi[1], fi[3] = at, f[5].strip() == b"1"
                    break
            return
        if len(f) < 9:
            return
        sf, df = _flags(f[3]), _flags(f[7])
        mine = sf & SELF == SELF and f[1].startswith(b"Player-")
        if mine or (df & SELF == SELF and f[5].startswith(b"Player-")):
            try:
                self._track.feed(at, self._line, body, mine)
            except (csv.Error, IndexError, ValueError, OverflowError):
                pass
        for name, fl in ((f[2], sf), (f[6], df)):
            if self.path is not None and fl & PLAYER and fl & (PARTY | RAID) and not fl & MINE and name != b"nil":
                self._see(name, fl, at)
        if ev in DAMAGE or ev in HEAL:
            mine_out, mine_in = sf & MINE, df & MINE and df & PLAYER and ev in DAMAGE
            if not (mine_out or mine_in):
                return
            full = body.split(b",")
            if full[-1] in (b"ST", b"AOE"):
                full.pop()
            sec = int(at)
            if ev in HEAL:  # amount, base amount, overhealing, absorbed, critical
                if mine_out:
                    self.out[sec] = self.out.get(sec, 0) + max(0, int(full[-5]) - int(full[-3]))
                return
            # amount, base amount, overkill, school, resisted, blocked, absorbed, critical, glancing, crushing
            amount = int(full[-10])
            if amount < 0:
                return
            if mine_out:
                self.out[sec] = self.out.get(sec, 0) + amount
                if sf & PLAYER and full[-3] == b"1" and amount > 0:
                    spell = _name(full[10]) if ev != b"SWING_DAMAGE" else "Melee"
                    self.crits.append((at, amount, spell))
            if mine_in:
                self.inc[sec] = self.inc.get(sec, 0) + amount
            return
        if ev == b"PARTY_KILL" and sf & MINE and sf & PLAYER:
            if f[5].startswith(b"Player-"):
                self._kb[f[5]] = at
                self.moments.append({"at": at, "kind": "kill", "who": _short(f[6])})
            else:
                self.moments.append({"at": at, "kind": "mob", "who": _name(f[6])})
            return
        if ev == b"UNIT_DIED" and f[9].strip() != b"1":  # 1 = unconscious, not dead
            if df & MINE and df & PLAYER:
                self.moments.append({"at": at, "kind": "death"})
            elif df & HOSTILE and df & PLAYER and at - self._kb.get(f[5], -99) > 2:
                self.moments.append({"at": at, "kind": "hk", "who": _short(f[6])})
            return
        if ev == b"SPELL_INTERRUPT" and sf & MINE:
            full = body.split(b",")
            self.moments.append({"at": at, "kind": "interrupt", "who": _short(f[6]), "spell": _name(full[-2])})
