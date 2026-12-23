"""World of Warcraft: its recording settings, its combat log timeline, and how that timeline reads and looks."""

from .. import TAG, Chip, Game, Heat, Kind, Mark, Multi, Places, Series, SpanKind, Spans, fmt_len, fmt_short, num
from .timeline import CombatLogs

RED, GOLD = "#e5484d", "#e8b04a"
MULTI = {2: "Double kill", 3: "Triple kill", 4: "Quadra kill", 5: "Penta kill"}
SHORT_ZONES = {"Alterac Valley": "AV", "Warsong Gulch": "WSG", "Arathi Basin": "AB", "Eye of the Storm": "EotS"}


def place(word: str):
    return lambda s: f"{s['label']} · {word} · {fmt_len(s['b'] - s['a'])}"


def pull(word: str):
    return lambda s: f"{s['label']} · {word} in {fmt_short(s['b'] - s['a'])}"


def kill(m: dict) -> str:
    if m.get("multi"):
        return f"{MULTI.get(m['multi']) or str(m['multi']) + ' kills'}: {m['who']}"
    return f"Killed {m['who']}"


LANES = (
    Spans("where", "Where", (
        SpanKind("world", place("open world"), "#33353c", ink="#c9c6bf", minor=True),
        SpanKind("bg", place("battleground"), "#8a2f33"),
        SpanKind("arena", place("arena"), "#9a5a1c"),
        SpanKind("instance", place("dungeon"), "#4f3a86"),
        SpanKind("loading", lambda s: "Loading screen",
                 "repeating-linear-gradient(135deg, #2c2d32 0 4px, #1c1d21 4px 8px)", over=True),
    ), gap="Not in the world (logged out, character select)", places=Places("Between zones", short=SHORT_ZONES)),
    Spans("bosses", "Bosses", (
        SpanKind("killed", pull("killed"), "#5e4596"),
        SpanKind("wipe", pull("wipe"), "#4a4c54"),
        SpanKind("pulled", pull("pulled"), "#4a4c54"),
    )),
    Spans("group", "Group", (
        SpanKind("party", lambda s: s["label"], "#24506e"),
        SpanKind("raid", lambda s: s["label"], "#2d3f73"),
    ), gap="Solo"),
    Heat("action", "Action", up=Series("Out", "Action: your damage and healing", GOLD),
         down=Series("taken", "Action: damage you take", RED)),
)

KINDS = (
    Kind("kill", kill, RED, hit=5, mark=Mark("circle", 10, 10), overview=True, legend="Kill",
         multi=Multi("Double kill or more", "multi-kill", "multi-kills"),
         chip=Chip("Kills", "kill", "kills", picked=True, counted=True)),
    Kind("death", lambda m: "You died", "#e8e6e1", hit=6, mark=Mark("diamond", 9, 9), overview=True,
         legend="You died", chip=Chip("Deaths", "death", "deaths")),
    Kind("big", lambda m: f"Big hit: {m['who']} {num(m['amount'])}", GOLD, hit=4, mark=Mark("circle", 8, 8),
         legend="Big hit", chip=Chip("Big hits", "big hit", "big hits")),
    Kind("interrupt", lambda m: f"Interrupted {m['who']}'s {m['spell']}", "#3fc1c9", hit=3.5,
         mark=Mark("square", 7, 7), legend="Interrupt", chip=Chip("Interrupts", "interrupt", "interrupts")),
    TAG,
    Kind("hk", lambda m: f"Honor kill: {m['who']}", "rgba(229, 72, 77, .55)", dot="rgba(229, 72, 77, .7)",
         hit=1.5, mark=Mark("tick", 2, 8), legend="Honor kill nearby"),
    Kind("mob", lambda m: f"Killed {m['who']}", "rgba(232, 176, 74, .45)", dot="rgba(232, 176, 74, .6)",
         hit=1.5, mark=Mark("tick", 2, 8), legend="Mob kill"),
    Kind("boss", lambda m: f"Boss down: {m['who']}", "#b48cff", hit=3, overview=True,
         chip=Chip("Bosses", "boss", "bosses", picked=True, counted=True)),
    Kind("zone", lambda m: f"Entered {m['who']}", "#4aa3e8", hit=3, overview=True),
)

GAME = Game("wow", "World of Warcraft",
            procs=lambda cfg: ("Wow.exe",) if cfg.proc is None else (cfg.proc,),
            audio=lambda cfg: "World of Warcraft" if cfg.audio is None else cfg.audio,
            timeline=lambda cfg: CombatLogs(cfg.wow), lanes=LANES, kinds=KINDS)
