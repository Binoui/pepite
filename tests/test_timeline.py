"""The combat log lined up with the recording: lanes, moments and the session list's summary."""

import os

from conftest import ME, T0, CombatLog, foe, friend, make_session, session_name, START, MOB
from pepite.games.wow.timeline import CombatLogs

NAME = session_name(START)
TWO_MINUTES = (6.0,) * 20


def lanes(tl: dict) -> dict:
    return {lane["id"]: lane for lane in tl["lanes"]}


def battle(desk) -> None:
    """A two-minute session: into Alterac Valley at 10 s, a double kill, a death, a boss, out at 100 s."""
    log = CombatLog(desk.logs, T0 - 30)
    log.zone(T0 - 28, 1, "Feralas")
    log.zone(T0 + 10, 30, "Alterac Valley")
    log.seen(T0 + 12, friend("Dez"))
    log.hit(T0 + 20, 500)
    log.heal(T0 + 20.5, 300, over=100)
    log.taken(T0 + 21, 150)
    log.kill(T0 + 30, foe("Foe")).died(T0 + 30.3, foe("Foe"))  # your own killing blow is not an honor kill too
    log.kill(T0 + 36, foe("Bar"))
    log.died(T0 + 50, foe("Baz"))
    log.kill(T0 + 55, MOB)
    log.interrupt(T0 + 60, foe("Pala"))
    log.died(T0 + 70, ("Player-1-0000000A", "Me-Realm-PvP-EU", 0x511))
    log.boss(T0 + 80, T0 + 95, "Oggleflint")
    log.zone(T0 + 100, 1, "Tanaris")
    log.seen(T0 + 110, friend("Dez"))
    log.write()
    (desk.logs / "Client.log").write_text(
        "11/20 20:00:09.400  Loading Screen Enable\n11/20 20:00:11.400  Loading Screen Disable\n")


def test_lanes_of_a_whole_session(desk):
    make_session(desk.root, TWO_MINUTES, tags=(T0 + 33,))
    battle(desk)
    tl = desk.get(f"/api/timeline?name={NAME}&part=0").json()
    assert tl["game"] == "wow"
    assert [lane["id"] for lane in tl["lanes"]] == ["where", "bosses", "group", "action"]
    where, bosses, group, action = (lanes(tl)[i] for i in ("where", "bosses", "group", "action"))
    assert where["spans"] == [
        {"a": 0.0, "b": 10.0, "kind": "world", "label": "Feralas", "tip": "Feralas · open world · 1 min"},
        {"a": 10.0, "b": 100.0, "kind": "bg", "label": "Alterac Valley",
         "tip": "Alterac Valley · battleground · 2 min"},
        {"a": 100.0, "b": 110.0, "kind": "world", "label": "Tanaris", "tip": "Tanaris · open world · 1 min"},
        {"a": 9.0, "b": 11.0, "kind": "loading", "label": "", "tip": "Loading screen"}]
    assert bosses["spans"] == [
        {"a": 80.0, "b": 95.0, "kind": "killed", "label": "Oggleflint", "tip": "Oggleflint · killed in 0:15"}]
    assert group["spans"] == [{"a": 0.0, "b": 120.0, "kind": "party", "label": "Party: Dez", "tip": "Party: Dez"}]
    assert tl["tags"] == [33.0]
    assert tl["moments"] == [
        {"t": 10.0, "kind": "zone", "text": "Entered Alterac Valley"},
        {"t": 30.0, "kind": "kill", "text": "Killed Foe"},
        {"t": 36.0, "kind": "kill", "text": "Double kill: Bar", "multi": 2},
        {"t": 50.0, "kind": "hk", "text": "Honor kill: Baz"},
        {"t": 55.0, "kind": "mob", "text": "Killed Zukk'ash Stinger"},
        {"t": 60.0, "kind": "interrupt", "text": "Interrupted Pala's Holy Light"},
        {"t": 70.0, "kind": "death", "text": "You died"},
        {"t": 95.0, "kind": "boss", "text": "Boss down: Oggleflint"}]
    out, taken = action["up"], action["down"]
    assert len(out) == len(taken) == 121
    # per wall-clock second, so a hit lands in the bucket of the second it was logged in
    assert {i: x for i, x in enumerate(out) if x} == {19: 700}  # 500 damage + 200 healing that wasn't overheal
    assert {i: x for i, x in enumerate(taken) if x} == {20: 150}


def test_a_part_gets_its_own_window(desk):
    make_session(desk.root, TWO_MINUTES, splits=(10,), tags=(T0 + 33, T0 + 75))
    battle(desk)
    tl = desk.get(f"/api/timeline?name={NAME}&part=1").json()  # from 60 s on
    assert [(x["a"], x["b"], x["label"]) for x in lanes(tl)["where"]["spans"]] == [
        (0.0, 40.0, "Alterac Valley"), (40.0, 50.0, "Tanaris")]
    assert [(x["a"], x["b"], x["tip"]) for x in lanes(tl)["bosses"]["spans"]] == [
        (20.0, 35.0, "Oggleflint · killed in 0:15")]
    assert tl["tags"] == [15.0]
    assert tl["moments"] == [
        {"t": 0.0, "kind": "interrupt", "text": "Interrupted Pala's Holy Light"},
        {"t": 10.0, "kind": "death", "text": "You died"},
        {"t": 35.0, "kind": "boss", "text": "Boss down: Oggleflint"}]
    assert len(lanes(tl)["action"]["up"]) == 61


def test_big_hits_are_the_top_crits(desk):
    make_session(desk.root, TWO_MINUTES)
    log = CombatLog(desk.logs, T0 - 5)
    for i in range(20):
        log.hit(T0 + 40 + i, 1231 + i, spell="Pyroblast", crit=True)
    log.hit(T0 + 90, 99999, spell="Fireball")  # not a crit
    log.write()
    moments = desk.get(f"/api/timeline?name={NAME}&part=0").json()["moments"]
    assert moments == [{"t": 59.0, "kind": "big", "text": "Big hit: Pyroblast 1.3k"}]  # 1250, rounded half up


def test_lengths_read_as_the_page_writes_them(desk):
    make_session(desk.root, (6.0,) * 700)
    log = CombatLog(desk.logs, T0 - 5)
    log.zone(T0 - 4, 1, "Feralas").zone(T0 + 150, 1, "Tanaris")
    log.boss(T0 + 200, T0 + 200 + 3723, "Ragnaros")
    log.write()
    tl = desk.get(f"/api/timeline?name={NAME}&part=0").json()
    assert lanes(tl)["where"]["spans"][0]["tip"] == "Feralas · open world · 3 min"  # 2.5 min rounds up
    assert lanes(tl)["bosses"]["spans"][0]["tip"] == "Ragnaros · killed in 1:02:03"


def test_a_raid_is_one_span_with_its_largest_count(desk):
    make_session(desk.root, TWO_MINUTES)
    log = CombatLog(desk.logs, T0 - 5)
    for i in range(7):
        log.seen(T0 + 5 + i, friend(f"Raider{i}", raid=True))
    log.seen(T0 + 6, friend("Dez"))
    log.write()
    [g] = lanes(desk.get(f"/api/timeline?name={NAME}&part=0").json())["group"]["spans"]
    assert g == {"a": 0.0, "b": 60.0, "kind": "raid", "label": "Raid · up to 8 players",
                 "tip": "Raid · up to 8 players"}


def test_no_combat_log_gives_empty_lanes(desk):
    make_session(desk.root, tags=(T0 + 3,))
    tl = desk.get(f"/api/timeline?name={NAME}&part=0").json()
    assert tl == {"game": "wow", "moments": [], "tags": [3.0], "lanes": [
        {"id": "where", "spans": []}, {"id": "bosses", "spans": []}, {"id": "group", "spans": []},
        {"id": "action", "up": [0] * 37, "down": [0] * 37}]}


def test_wow_declares_every_kind_it_emits(desk):
    make_session(desk.root, (6.0,) * 50, tags=(T0 + 5,))
    log = CombatLog(desk.logs, T0 - 30)
    log.zone(T0 - 28, 1, "Feralas").zone(T0 + 20, 30, "Alterac Valley")
    log.zone(T0 + 60, 572, "Ruins of Lordaeron").zone(T0 + 100, 409, "Molten Core")
    log.seen(T0 + 21, friend("Dez"))
    for i in range(7):
        log.seen(T0 + 200 + i, friend(f"Raider{i}", raid=True))
    log.kill(T0 + 30, foe("Foe")).kill(T0 + 35, foe("Bar")).kill(T0 + 40, MOB).died(T0 + 45, foe("Baz"))
    log.interrupt(T0 + 50, foe("Pala")).died(T0 + 70, ME)
    for i in range(20):
        log.hit(T0 + 110 + i, 1000 + i, spell="Pyroblast", crit=True)
    log.boss(T0 + 140, T0 + 150, "Lucifron").boss(T0 + 160, T0 + 170, "Magmadar", ok=False)
    log.add(T0 + 280, 'ENCOUNTER_START,2733,"Gehennas",1,5,409').taken(T0 + 290, 10)  # a pull that never ends
    log.write()
    (desk.logs / "Client.log").write_text("11/20 20:00:19.400  Loading Screen Enable\n"
                                          "11/20 20:00:21.400  Loading Screen Disable\n")
    tl = desk.get(f"/api/timeline?name={NAME}&part=0").json()
    wow = desk.get("/api/games").json()["wow"]
    assert {m["kind"] for m in tl["moments"]} == {k["id"] for k in wow["kinds"]} - {"tag"}
    for lane in wow["lanes"]:
        if lane["type"] == "spans":
            assert {x["kind"] for x in lanes(tl)[lane["id"]]["spans"]} == set(lane["kinds"]), lane["id"]


def test_session_list_summary(desk):
    make_session(desk.root, TWO_MINUTES, splits=(10,))
    battle(desk)
    first, second = desk.get("/api/state").json()["sessions"][0]["parts"]
    assert first["summary"] == {"places": [{"name": "AV", "n": 1}], "counts": [
        {"n": 2, "one": "kill", "many": "kills"}, {"n": 1, "one": "multi-kill", "many": "multi-kills"}]}
    assert second["summary"] == {"places": [{"name": "AV", "n": 1}], "counts": [
        {"n": 1, "one": "boss", "many": "bosses"}]}


def test_summary_of_open_world_play_names_the_zones(desk):
    make_session(desk.root, TWO_MINUTES)
    log = CombatLog(desk.logs, T0 - 5)
    log.zone(T0 - 4, 1, "Feralas").zone(T0 + 20, 1, "Tanaris").zone(T0 + 100, 0, "Stranglethorn Vale")
    log.seen(T0 + 119, friend("Dez"))
    log.write()
    summary = desk.get("/api/state").json()["sessions"][0]["parts"][0]["summary"]
    assert summary["places"] == [{"name": "Tanaris", "n": 1}, {"name": "Feralas", "n": 1}]


def test_repeated_invalid_timestamps_do_not_borrow_the_last_valid_time(desk):
    make_session(desk.root)
    log = CombatLog(desk.logs, T0).kill(T0 + 1, foe("Ash")).kill(T0 + 4, foe("Ember")).write()
    header, first, last = log.read_text().splitlines(keepends=True)
    invalid = "99/99/2026 " + first.split(" ", 1)[1]
    log.write_text(header + invalid * 2 + last)
    tl = desk.get(f"/api/timeline?name={NAME}&part=0").json()
    assert tl["moments"] == [{"t": 4.0, "kind": "kill", "text": "Killed Ember"}]


def kills(logs):
    return [m["who"] for m in logs.build(T0, 10)["moments"]]


def test_replacing_a_log_with_the_same_size_and_timestamp(desk):
    logs = CombatLogs(desk.wow)
    path = CombatLog(desk.logs, T0).kill(T0 + 2, foe("Ash")).write()
    written = path.stat()
    assert kills(logs) == ["Ash"]
    path.rename(desk.wow / "old.txt")
    assert kills(logs) == []
    CombatLog(desk.logs, T0).kill(T0 + 2, foe("Sky")).write()
    os.utime(path, ns=(written.st_atime_ns, written.st_mtime_ns))
    assert kills(logs) == ["Sky"]


def test_rewriting_a_log_in_place_at_the_same_length(desk):
    logs = CombatLogs(desk.wow)
    path = CombatLog(desk.logs, T0).kill(T0 + 2, foe("Ash")).write()
    os.utime(path, (T0 + 3, T0 + 3))
    assert kills(logs) == ["Ash"]
    CombatLog(desk.logs, T0).kill(T0 + 2, foe("Sky")).write()
    os.utime(path, (T0 + 4, T0 + 4))
    assert kills(logs) == ["Sky"]


def test_log_grows_from_an_inserted_line(desk):
    logs = CombatLogs(desk.wow)
    log = CombatLog(desk.logs, T0).kill(T0 + 4, foe("Sky"))
    log.write()
    assert kills(logs) == ["Sky"]
    log.kill(T0 + 2, foe("Ash")).write()
    assert kills(logs) == ["Ash", "Sky"]


def test_appended_kills_appear_once_when_the_line_is_complete(desk):
    logs = CombatLogs(desk.wow)
    path = CombatLog(desk.logs, T0).kill(T0 + 2, foe("Ash")).kill(T0 + 4, foe("Sky")).write()
    header, first, last = path.read_bytes().splitlines(keepends=True)
    path.write_bytes(header + first)
    assert kills(logs) == ["Ash"]
    with path.open("ab") as f:
        f.write(last[:-1])
    assert kills(logs) == ["Ash"]
    with path.open("ab") as f:
        f.write(b"\n")
    assert kills(logs) == ["Ash", "Sky"]
    assert kills(logs) == ["Ash", "Sky"]
