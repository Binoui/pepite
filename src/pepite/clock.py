"""The clocks a recording is read on, all in seconds.

wall     this machine's clock, as epoch seconds: combat log lines, tags on disk, file times
session  from the first frame of a session
part     from the first frame of one part of a session; the page and its API only speak this one
clip     into an exported file (export.py)
"""

from dataclasses import dataclass


@dataclass(frozen=True)
class Step:
    session_start: float
    session_end: float
    wall_delta: float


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
            if t <= step.session_start:
                break
            if t < step.session_end:
                shift += step.wall_delta * (t - step.session_start) / (step.session_end - step.session_start)
                break
            shift += step.wall_delta
        return round(self.start + (t + shift), 6)

    def session(self, part_t: float) -> float:
        return self.offset + part_t

    def of_session(self, session_t: float) -> float:
        return session_t - self.offset

    def of_wall(self, wall: float) -> float:
        t = wall - self.start
        for step in self.steps:
            if t <= step.session_start:
                break
            if t < step.session_end + step.wall_delta:
                span = step.session_end - step.session_start + step.wall_delta
                t -= step.wall_delta * (t - step.session_start) / span
                break
            t -= step.wall_delta
        return self.of_session(t)
