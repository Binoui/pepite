"""The games pepite records, and what each one puts on the timeline.

A game is one entry in GAMES, made in its own folder: how to spot it and record its sound, a builder for its
timeline, and two tables the page draws that timeline from. Game-specific timeline behaviour and presentation
live in games/. For older sessions, store.py uses wow when the game file is missing. config.py holds the
game environment defaults.

A game supplies a builder from Config or an EventTimeline whose build function receives the session's
events. A game whose events come from outside the recording may also supply a collector factory that the
recorder starts after Store.begin and closes before Store.end. Builders receive a wall-clock start and
a duration. CombatLogs can also take a recording clock as its start. All builders return seconds from
the start of the requested video range.

    {"lanes": {lane id: data, ...}, "moments": [moment, ...]}

    spans lane   [{"a": 10.0, "b": 100.0, "kind": "bg", "label": "Alterac Valley"}, ...]   label is optional
    heat lane    {"up": [n, ...], "down": [n, ...]}, one value per second, int(dur) + 1 of each
    moment       {"t": 36.0, "kind": "kill", "who": "Bar", "multi": 2}, sorted by t

A lane left out is empty. Every kind a builder emits is in its game's tables. The server words each span and
moment with its kind. A moment's sentence may read fields specific to its kind, such as who. The builder
must emit the fields the sentence reads. Exported clips keep those fields. The tag kind is reserved for your
tags. multi (2, 3...) is a moment's place in a streak: the page rings it and the session list counts streaks.

The tables:

    lanes   drawn in this order, each Spans or Heat
    kinds   the moment kinds, most important first, with TAG where your tags go. The legend, the chips (picked
            ones first) and the session list's counts read in this order. Earlier kinds draw on top and win the
            hover, kinds without a mark rank below every kind with one, and your tags are always on top.
"""

from collections.abc import Callable, Mapping
from dataclasses import asdict, dataclass, field
from decimal import ROUND_HALF_UP, Decimal
from functools import cached_property
from math import floor, fmod
from typing import TYPE_CHECKING, Protocol

if TYPE_CHECKING:
    from ..config import Config

SHAPES = ("circle", "diamond", "square", "bar", "tick")  # the marks web/style.css draws
TAG = "tag"  # where your tags go among a game's kinds; the page draws and words them the same for every game


Emit = Callable[[list[dict]], None]


class Collector(Protocol):
    def close(self) -> None:
        """Stop collecting. Returns once nothing more will be written and any port is free."""
        ...


class Timeline(Protocol):
    def build(self, t0: float, dur: float) -> dict:
        """What happened from wall-clock t0 through t0 + dur, as this module's docstring says."""
        ...


@dataclass(frozen=True)
class EventTimeline:
    build: Callable[[list[dict], float, float], dict]


@dataclass(frozen=True)
class SpanKind:
    id: str
    says: Callable[[dict], str]  # the hover text of one span
    fill: str                    # its CSS background
    ink: str | None = None       # its text colour, when not the page's
    over: bool = False           # drawn over the others and hovered first; clicks and list headings skip it
    minor: bool = False          # a place the session list names only when the part has no other


@dataclass(frozen=True)
class Places:
    """Set on the lane of the places you went: they head the moment list and the session list names them."""
    between: str                                            # the heading of moments outside every place
    short: Mapping[str, str] = field(default_factory=dict)  # shorter names for the session list


@dataclass(frozen=True)
class Spans:
    id: str
    label: str
    kinds: tuple[SpanKind, ...]
    gap: str = ""                 # the hover text where no span is
    places: Places | None = None


@dataclass(frozen=True)
class Series:
    says: str    # its word in the hover, as "Out" in "Out 1.2k/s"
    legend: str
    color: str


@dataclass(frozen=True)
class Heat:
    id: str
    label: str
    up: Series    # drawn above the midline
    down: Series  # drawn below it


@dataclass(frozen=True)
class Mark:
    shape: str  # one of SHAPES
    w: float    # px
    h: float


@dataclass(frozen=True)
class Chip:
    label: str              # "Big hits"
    one: str                # "big hit"
    many: str               # "big hits"
    picked: bool = False    # listed until you pick otherwise
    counted: bool = False   # the session list counts it


@dataclass(frozen=True)
class Multi:
    legend: str  # "Double kill or more"
    one: str     # "multi-kill"
    many: str


@dataclass(frozen=True)
class Kind:
    id: str
    says: Callable[[dict], str]  # the sentence for one moment
    color: str                   # its mark, dot and overview line
    hit: float                   # px from its centre at which the pointer is on it
    mark: Mark | None = None     # drawn in the moments row; without one it is only named on the strip
    dot: str | None = None       # its dot's colour, when not its mark's
    overview: bool = False
    legend: str | None = None
    multi: Multi | None = None   # its moments can be streaks
    chip: Chip | None = None     # the moment list can show it


@dataclass(frozen=True)
class Game:
    id: str
    title: str
    procs: Callable[["Config"], tuple[str, ...]]  # process names, any of which running starts a recording
    audio: Callable[["Config"], str]              # the PipeWire application whose sound is recorded
    timeline: Callable[["Config"], Timeline] | EventTimeline
    lanes: tuple[Spans | Heat, ...] = ()
    kinds: tuple[Kind | str, ...] = ()
    collector: Callable[["Config", Emit], Collector] | None = None

    def __post_init__(self) -> None:
        ids = [k if k == TAG else k.id for k in self.kinds]
        lanes = [lane.id for lane in self.lanes]
        spans = [[k.id for k in lane.kinds] for lane in self.lanes if isinstance(lane, Spans)]
        for listed in (ids, lanes, *spans):
            if len(set(listed)) < len(listed):
                raise ValueError(f"{self.id}: an id is declared twice in {listed}")
        for k in self.kinds:
            if k != TAG and k.mark and k.mark.shape not in SHAPES:
                raise ValueError(f"{self.id}: {k.id} has the shape {k.mark.shape!r}, not one of {SHAPES}")

    @cached_property
    def moment(self) -> dict[str, Kind]:
        return {k.id: k for k in self.kinds if k != TAG}

    def tables(self) -> dict:
        """What /api/games gives the page for this game: everything but what only the server reads."""
        return {"title": self.title, "lanes": [_lane(lane) for lane in self.lanes],
                "kinds": [{"id": TAG} if k == TAG else _kind(k) for k in self.kinds]}


def _lane(lane: Spans | Heat) -> dict:
    if isinstance(lane, Heat):
        return {"id": lane.id, "type": "heat", "label": lane.label, "up": asdict(lane.up), "down": asdict(lane.down)}
    return {"id": lane.id, "type": "spans", "label": lane.label, "gap": lane.gap,
            "kinds": {k.id: {"fill": k.fill, "ink": k.ink, "over": k.over} for k in lane.kinds},
            "places": {"between": lane.places.between} if lane.places else None}


def _kind(k: Kind) -> dict:
    chip = k.chip and {"label": k.chip.label, "one": k.chip.one, "many": k.chip.many, "picked": k.chip.picked}
    return {"id": k.id, "color": k.color, "hit": k.hit, "mark": k.mark and asdict(k.mark), "dot": k.dot,
            "overview": k.overview, "legend": k.legend, "multi": k.multi and k.multi.legend, "chip": chip}


# Python and JS both format the double nearest 1.15 as 1.1 at one decimal place. They differ on exact ties
# such as 1.25, where JS rounds half up.

def _round(x: float) -> int:
    return floor(x) + (x - floor(x) >= 0.5)


def fmt_len(s: float) -> str:
    """'1 min', '1 h 5 min'."""
    return f"{floor(s / 3600)} h {_round(fmod(s, 3600) / 60)} min" if s >= 3600 else f"{max(1, _round(s / 60))} min"


def fmt_short(s: float) -> str:
    """'0:15', '1:02:03'."""
    h, m, sec = floor(s / 3600), floor(fmod(s, 3600) / 60), floor(fmod(s, 60))
    return f"{h}:{m:02}:{sec:02}" if h else f"{m}:{sec:02}"


def num(x: float) -> str:
    """'999', '1.3k', '2.0M'."""
    for size, unit in ((1e6, "M"), (1e3, "k")):
        if x >= size:
            return f"{Decimal(x / size).quantize(Decimal('0.1'), ROUND_HALF_UP)}{unit}"
    return str(_round(x))


from . import cs2, wow

GAMES = {game.id: game for game in (wow.GAME, cs2.GAME)}
