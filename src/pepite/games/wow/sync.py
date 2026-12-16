"""One chosen combat log, aligned to an imported video's elapsed clock."""

from collections.abc import Iterable
from dataclasses import dataclass
from datetime import datetime, timezone

from . import GAME
from .parse import Log
from .timeline import Window, _fights, _location, _moments


@dataclass(frozen=True)
class Snapshot:
    moments: tuple[dict, ...]
    crits: tuple[tuple[float, int, str], ...]
    zones: tuple[tuple[float, str, str], ...]
    breaks: tuple[tuple[float, float], ...]
    fights: tuple[tuple[float, float | None, str, bool | None], ...]
    last_at: float

    @classmethod
    def parse(cls, lines: Iterable[bytes]) -> "Snapshot":
        log = Log()
        for line in lines:
            if len(line) > 65536:
                raise ValueError("This line is too long for a WoW combat log.")
            log.feed(line)
        for _, end, boss, ok, _ in log.fights:
            if ok:
                log.moments.append({"at": end, "kind": "boss", "who": boss})
        if not log.moments:
            raise ValueError("No matching events found. Choose a WoW combat log with kills, deaths or interrupts.")
        log.moments.sort(key=lambda m: m["at"])
        return cls(tuple(log.moments), tuple(log.crits), tuple(log.zones), tuple(log.breaks),
                   tuple((a, b, boss, ok) for a, b, boss, ok, _ in log.fights), log.last_at)

    def choice(self, index: int) -> dict:
        moment = self.moments[index]
        stamp = datetime.fromtimestamp(moment["at"], timezone.utc)
        return {"index": index, "clock": stamp.strftime("%Y-%m-%d %H:%M:%S.%f")[:-3],
                "text": GAME.moment[moment["kind"]].says(moment)}

    def choices(self) -> list[dict]:
        return [self.choice(i) for i in range(len(self.moments))]

    def match(self, index: int, video_t: float, duration: float) -> "Pair":
        if type(index) is not int or not 0 <= index < len(self.moments):
            raise ValueError("Choose an event from the log.")
        if type(video_t) not in (int, float) or not 0 <= video_t <= duration:
            raise ValueError("Choose a frame within the recording.")
        return Pair(self, index, video_t)


@dataclass(frozen=True)
class Pair:
    snapshot: Snapshot
    index: int
    video_t: float

    def build(self, elapsed: float, duration: float) -> dict:
        origin = self.snapshot.moments[self.index]["at"] - self.video_t
        w = Window(origin + elapsed, duration)
        logs = [self.snapshot]
        location = _location(logs, w)
        return {"lanes": {"where": location, "bosses": _fights(logs, w)},
                "moments": _moments(logs, w, location, [])}
