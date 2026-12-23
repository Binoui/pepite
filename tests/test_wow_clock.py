import os

import pytest

from conftest import ME, START, T0, CombatLog, foe, make_session, unit
from pepite.config import Config
from pepite.desk import Desk


@pytest.mark.parametrize("shift", [0.6, -0.6])
def test_wow_events_across_a_pc_clock_change(desk, shift):
    path = make_session(desk.root, (6,) * 14, splits=[4], tags=[T0 + 48 + shift])
    for i in range(6, 14):
        end = T0 + (i + 1) * 6 + shift
        os.utime(path / f"seg{i:05d}.m4s", (end, end))

    after = T0 + shift
    aura = f'{unit(ME)},{unit(ME)},301091,"Alliance Flag",0x1,BUFF'
    log = CombatLog(desk.logs, T0).zone(T0 + 1, 489, "Warsong Gulch")
    log.add(T0 + 31, f"SPELL_AURA_APPLIED,{aura}").kill(T0 + 34, foe("Ash"))
    log.kill(after + 43.9, foe("Snow")).add(after + 44, f"SPELL_AURA_REFRESH,{aura}")
    log.add(after + 47, f"SPELL_AURA_REMOVED,{aura}").died(after + 50, ME).write()

    save = desk.wow / "WTF/Account/Test/SavedVariables/Pepite.lua"
    save.parent.mkdir(parents=True)
    save.write_text(f"""PepiteEvents = {{
    "1|{int(START)}|1|1|49650|Me|489|Warsong Gulch|tag|",
    "1|{int(START) + 46}|2|1|{2400 + round(1000 * shift)}|Me|489|Warsong Gulch|tag|",
}}
""")
    app = Desk(Config.from_env(desk.env()))
    session = app.session(path.name)
    part = app.timeline(path.name, 1)
    kills = [e for e in part["moments"] if e["kind"] == "kill"]
    assert [k["t"] for k in kills] == [10, 19.9]
    assert kills[1]["multi"] == 2
    assert part["tags"] == [24]

    timeline = app.timelines["wow"]
    clip = timeline.gameplay(session, 30, 20)
    assert [(e["source"], e["t"]) for e in clip["events"]] == [
        ("log", 4), ("log", 13.9), ("addon", 18), ("desktop", 18), ("addon", 19.25)]
    carry, = clip["states"]
    assert (carry["start"], carry["end"]) == (1, 17)
    assert carry["changes"] == [{"t": 14, "refresh": True}]
    later = timeline.gameplay(session, 43, 7)
    assert later["states"][0]["prior_seconds"] == 12
    assert later["events"][-1]["id"] == clip["events"][-1]["id"]
    assert [e["t"] for e in later["events"]] == [0.9, 5, 5, 6.25]

    double, = app.find({"action": "double"})["results"]
    assert (double["part"], double["t"], double["end"]) == (1, 19.9, 24.9)
    assert "9.900 s" in double["reason"]
    carry, = app.find({"action": "flag"})["results"]
    assert "16.000 s" in carry["reason"]
    assert carry["end"] == 28
