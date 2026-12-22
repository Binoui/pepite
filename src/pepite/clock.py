"""The clocks a recording is read on, all in seconds.

wall     this machine's clock, as epoch seconds: combat log lines, tags on disk, file times
session  from the first frame of a session
part     from the first frame of one part of a session; the page and its API only speak this one
clip     into an exported file (export.py)

Video time stays continuous when the machine's clock changes. The piece containing a change
gives us its bounds, so we spread the change over that piece in both directions.
"""

from dataclasses import dataclass


@dataclass(frozen=True)
class Step:
    start: float  # session seconds
    end: float
    delta: float  # wall seconds gained or lost during this piece


@dataclass(frozen=True)
class Clock:
    start: float         # wall-clock time of the session's first frame
    offset: float = 0.0  # session seconds at which the part starts; 0 is the whole session
    steps: tuple[Step, ...] = ()

    def wall(self, part_t: float) -> float:
        if not self.steps:
            return self.start + self.offset + part_t
        t = self.session(part_t)
        shift = 0.0
        for step in self.steps:
            if t <= step.start:
                break
            if t < step.end:
                shift += step.delta * (t - step.start) / (step.end - step.start)
                break
            shift += step.delta
        return round(self.start + (t + shift), 6)

    def session(self, part_t: float) -> float:
        return self.offset + part_t

    def of_session(self, session_t: float) -> float:
        return session_t - self.offset

    def of_wall(self, wall: float) -> float:
        t = wall - self.start
        for step in self.steps:
            if t <= step.start:
                break
            if t < step.end + step.delta:
                t -= step.delta * (t - step.start) / (step.end - step.start + step.delta)
                break
            t -= step.delta
        return self.of_session(t)
