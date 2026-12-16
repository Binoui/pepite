"""One chosen combat log, aligned to an imported video's elapsed clock."""

import uuid
from collections.abc import Iterable
from dataclasses import dataclass
from datetime import datetime, timezone

from . import GAME
from .parse import Log
from .timeline import Window, _fights, _heat, _location, _moments

MAX_LINE = 65536
MIN_TIME = datetime.min.replace(tzinfo=timezone.utc).timestamp()
MAX_TIME = datetime.max.replace(tzinfo=timezone.utc).timestamp()
MOMENT_FIELDS = {"kill": {"who"}, "hk": {"who"}, "mob": {"who"}, "boss": {"who"},
                 "interrupt": {"who", "spell"}, "death": set()}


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
                   tuple((a, b, boss, ok) for a, b, boss, ok, _ in log.fights), log.last_at, log.out, log.inc)

    @classmethod
    def restore(cls, data: dict) -> "Snapshot":
        def time(t: object) -> bool:
            return type(t) in (float, int) and MIN_TIME <= t < MAX_TIME

        def activity(series: dict) -> dict[int, int]:
            if not isinstance(series, dict) or not all(type(v) is int and v >= 0 for v in series.values()):
                raise ValueError
            values = {int(k): v for k, v in series.items()}
            if not all(time(t) for t in values):
                raise ValueError
            return values

        moments = tuple(data["moments"])
        for m in moments:
            fields = MOMENT_FIELDS[m["kind"]]
            if (not time(m["at"]) or set(m) != fields | {"at", "kind"}
                    or not all(isinstance(m[k], str) for k in fields)):
                raise ValueError
        crits, zones, breaks, fights = (tuple(map(tuple, data[k])) for k in ("crits", "zones", "breaks", "fights"))
        if not (time(data["last_at"])
                and all(time(t) and type(n) is int and n > 0 and isinstance(s, str) for t, n, s in crits)
                and all(time(t) and isinstance(i, str) and isinstance(s, str) for t, i, s in zones)
                and all(time(a) and time(b) for a, b in breaks)
                and all(time(a) and isinstance(s, str) and ((b is None and ok is None) or
                        (time(b) and type(ok) is bool)) for a, b, s, ok in fights)):
            raise ValueError
        return cls(moments, crits, zones, breaks, fights, data["last_at"],
                   activity(data["out"]), activity(data["inc"]))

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

    def build(self, elapsed: float, duration: float) -> dict:
        origin = self.snapshot.moments[self.index]["at"] - self.video_t
        w = Window(origin + elapsed, duration)
        logs = [self.snapshot]
        location = _location(logs, w)
        return {"lanes": {"where": location, "bosses": _fights(logs, w), "action": _heat(logs, w)},
                "moments": _moments(logs, w, location, [])}
