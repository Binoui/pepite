import json

from conftest import ME, MOB, START, T0, CombatLog, foe, friend, make_session, needs_ffmpeg, unit
from test_pairing import attach, edit, import_video

JSON = {"Content-Type": "application/json"}
NIL = "0000000000000000,nil,0x80000000,0x80000000"
FLAG = f'{NIL},{unit(ME)},301091,"Alliance Flag",0x1,BUFF'
SKULL = f'SPELL_CAST_SUCCESS,{unit(ME)},{NIL},5024,"Flee",0x1'


def find(desk, **query):
    response = desk.request("/api/find", query, JSON)
    assert response.status == 200, response.body
    return response.json()


def test_local_json_and_filters(desk):
    assert desk.post("/api/find").status == 415
    assert desk.request("/api/find", {}, {**JSON, "Origin": "null"}).status == 403
    for bad in ({"game": "cs2"}, {"action": []}, {"action": "capture"}, {"zone": True}, {"spell": 5024},
                {"opponent": "x" * 129}, {"boss": None}, {"date": "2026-02-29"}, {"date": "20261120"},
                {"offset": -1}, {"offset": True}, {"offset": 1.5}, {"offset": 2**64}, {"unknown": "filter"},
                {"action": "death", "spell": "Fireball"}, {"action": "death", "opponent": "Ash"},
                {"action": "double", "spell": "Fireball"}, {"action": "flag", "opponent": "Ash"}):
        response = desk.request("/api/find", bad, JSON)
        assert response.status == 400 and response.json()["error"]
    assert find(desk) == {"results": [], "more": False}


def test_double_kill_uses_each_recordings_own_clock_and_part(desk):
    first = make_session(desk.root, [6] * 10, splits=[2])
    second = make_session(desk.root, start=START + 86400)
    make_session(desk.root, start=START + 86401, game="cs2")
    log = CombatLog(desk.logs, T0 - 20).zone(T0, 489, "Warsong Gulch")
    log.kill(T0 + 11, foe("Outside")).kill(T0 + 12, foe("Solo"))
    log.zone(T0 + 20, 529, "Arathi Basin")
    log.kill(T0 + 30, foe("Ash")).kill(T0 + 35.772, foe("Ember")).write()
    log = CombatLog(desk.logs, T0 + 86400).zone(T0 + 86400, 529, "Arathi Basin")
    log.kill(T0 + 86401, foe("Gale")).kill(T0 + 86404, foe("Mist")).write()

    [recent, old] = find(desk, game="wow", action="double")["results"]
    assert (recent["name"], recent["part"], recent["start"], recent["end"]) == (second.name, 0, 0, 9)
    assert old == {"name": first.name, "part": 1, "revision": None, "t": 23.772, "start": 3, "end": 28.772,
                   "reason": old["reason"], "zone": "Arathi Basin", "boss": ""}
    assert all(word in old["reason"] for word in ("Ash", "Ember", "5.772"))
    assert find(desk, date=first.name[:10], zone=" ab ", action="double", opponent="ASH")["results"] == [old]
    assert not find(desk, action="double", zone="wsg")["results"]
    assert not find(desk, action="double", opponent="Solo")["results"]
    assert not find(desk, action="triple")["results"]
    [edge] = find(desk, action="kill", opponent="Solo")["results"]
    assert (edge["part"], edge["t"]) == (1, 0)


def test_streak_needs_distinct_personal_kills_in_one_life_visit_login_and_log(desk):
    make_session(desk.root, [6] * 30)
    a, b = foe("Ash"), foe("Bramble")
    log = CombatLog(desk.logs, T0 - 1).zone(T0, 529, "Arathi Basin")
    log.kill(T0 + 1, a).kill(T0 + 2, a).kill(T0 + 3, MOB).died(T0 + 4, b)
    log.add(T0 + 5, f"PARTY_KILL,{unit(friend('Ally'))},{unit(b)},0")
    log.kill(T0 + 20, a).died(T0 + 21, ME).kill(T0 + 22, b)
    log.kill(T0 + 40, a).zone(T0 + 41, 489, "Warsong Gulch").zone(T0 + 42, 529, "Arathi Basin").kill(T0 + 43, b)
    log.kill(T0 + 60, a).add(T0 + 61, "COMBAT_LOG_VERSION,22").kill(T0 + 62, b)
    alt = ("Player-1-0000000B", "Alt-Realm", ME[2])
    log.kill(T0 + 80, a).add(T0 + 81, f"PARTY_KILL,{unit(alt)},{unit(b)},0")
    log.kill(T0 + 100, a).write()
    CombatLog(desk.logs, T0 + 101).kill(T0 + 102, b).write()
    assert not find(desk, action="double")["results"]

    log.zone(T0 + 110, 529, "Arathi Basin").kill(T0 + 120, a)
    log.zone(T0 + 121, 529, "Arathi Basin").kill(T0 + 130, b).kill(T0 + 139, foe("Gale")).write()
    [run] = find(desk, action="triple", opponent="bram")["results"]
    assert (run["start"], run["end"]) == (105, 144)
    assert all(word in run["reason"] for word in ("Ash", "Bramble", "Gale"))
    assert find(desk, action="double")["results"] == [run]


def test_spell_and_opponent_belong_to_one_interrupt_and_boss_to_one_pull(desk):
    make_session(desk.root)
    log = CombatLog(desk.logs, T0).zone(T0, 30, "Alterac Valley")
    log.interrupt(T0 + 1, foe("Ash"), "Fireball").interrupt(T0 + 2, foe("Gale"))
    log.add(T0 + 3, f'SPELL_INTERRUPT,{unit(foe("Mist"))},{unit(ME)},2139,"Counterspell",0x40,10329,"Holy Light",2')
    log.hit(T0 + 4, 100, target=foe("Ash"))
    log.zone(T0 + 5, 409, "Molten Core").died(T0 + 6, ME)
    log.boss(T0 + 7, T0 + 12, "Gehennas", ok=False).died(T0 + 8, ME).died(T0 + 12, ME)
    log.add(T0 + 17, 'ENCOUNTER_START,2733,"Ragnaros",1,5,409').died(T0 + 18, ME).write()

    [hit] = find(desk, action="interrupt", zone="AV", opponent="gal", spell="LIGHT")["results"]
    assert hit["t"] == 2 and all(s in hit["reason"] for s in ("Holy Light", "Counterspell", "Gale"))
    for term in ("Counterspell", "2139", "10329"):
        assert find(desk, action="interrupt", opponent="Gale", spell=term)["results"] == [hit]
    assert not find(desk, spell="Holy Light", opponent="Ash")["results"]
    assert not find(desk, opponent="Me")["results"]
    assert not find(desk, action="interrupt", opponent="Mist")["results"]
    assert [r["t"] for r in find(desk, opponent="Ash", spell="Frost")["results"]] == [4]
    [wipe] = find(desk, action="death", boss="gehen", zone="core")["results"]
    assert (wipe["t"], wipe["boss"], wipe["zone"]) == (8, "Gehennas", "Molten Core")
    assert not find(desk, action="death", boss="Gehen", zone="AV")["results"]
    assert [r["t"] for r in find(desk, action="death", boss="Rag")["results"]] == [18]
    assert not find(desk, spell="None")["results"]


def test_search_for_a_visit_or_encounter_also_keeps_matching_events(desk):
    make_session(desk.root, [6] * 30)
    log = CombatLog(desk.logs, T0 - 20).zone(T0 + 10, 389, "Ragefire Chasm")
    log.boss(T0 + 50, T0 + 95, "Oggleflint").hit(T0 + 53, 543).zone(T0 + 116, 0, "Durotar").write()
    [place] = find(desk, zone="Ragefire")["results"]
    assert (place["start"], place["t"], place["end"], place["zone"]) == (0, 10, 15, "Ragefire Chasm")
    [boss] = find(desk, boss="Oggleflint")["results"]
    assert (boss["start"], boss["t"], boss["end"], boss["boss"]) == (35, 50, 100, "Oggleflint")
    assert not find(desk, zone="Durotar", boss="Oggleflint")["results"]
    log.zone(T0 + 62, 389, "Ragefire Chasm").interrupt(T0 + 69, foe("Ash")).write()
    assert [r["t"] for r in find(desk, zone="Ragefire")["results"]] == [10, 69]
    assert [r["t"] for r in find(desk, zone="Ragefire", boss="Oggle")["results"]] == [50, 69]


def test_flag_requires_the_players_item_use_during_the_visible_carry(desk):
    make_session(desk.root, [6] * 15)
    log = CombatLog(desk.logs, T0 - 20).zone(T0 - 15, 489, "Warsong Gulch")
    log.add(T0 - 5, f"SPELL_AURA_APPLIED,{FLAG}").add(T0 + 1, SKULL).add(T0 + 11, f"SPELL_AURA_REMOVED,{FLAG}")
    log.add(T0 + 20, SKULL).add(T0 + 21, f"SPELL_AURA_APPLIED,{FLAG}")
    log.add(T0 + 22, f'SPELL_CAST_SUCCESS,{unit(foe("Ash"))},{unit(ME)},5024,"Flee",0x1')
    log.add(T0 + 23, f'SPELL_PERIODIC_DAMAGE,{unit(ME)},{unit(ME)},5024,"Flee",0x1,10,10,-1,1,0,0,0,nil,nil,nil')
    log.add(T0 + 25, f"SPELL_AURA_REMOVED,{FLAG}").add(T0 + 25, SKULL)
    log.add(T0 + 42, f"SPELL_AURA_APPLIED,{FLAG}").add(T0 + 42, SKULL)
    log.add(T0 + 87, f"SPELL_AURA_REMOVED,{FLAG}").write()

    assert len(find(desk, action="flag")["results"]) == 3
    runs = find(desk, action="flag", zone="WSG", spell="Skull")["results"]
    assert [(r["start"], r["t"], r["end"]) for r in runs] == [(0, 1, 16), (27, 42, 90)]
    assert all(s in runs[1]["reason"] for s in ("45", "Alliance", "Skull of Impending Doom", "Flee"))
    assert "captur" not in runs[1]["reason"].lower()
    for term in ("5024", "4984", "FLEE", "impending"):
        assert find(desk, action="flag", spell=term)["results"] == runs
    assert [e["t"] for e in find(desk, action="cast", spell="skull")["results"]] == [1, 20, 25, 42]
    assert not find(desk, action="cast", spell="skull", opponent="Ash")["results"]


def test_paging_limits_results_and_reruns_see_current_sources(desk, tmp_path):
    recording = make_session(desk.root)
    assert not find(desk)["results"]
    log = CombatLog(desk.logs, T0)
    for i in range(26):
        log.kill(T0 + i, foe(f"Player{i}"))
    path = log.write()
    page = find(desk)
    assert page["more"] and [r["t"] for r in page["results"]] == list(range(25))
    last = find(desk, offset=25)
    assert not last["more"] and [r["t"] for r in last["results"]] == [25]
    path.rename(tmp_path / "old.txt")
    assert not find(desk)["results"]
    CombatLog(desk.logs, T0).kill(T0 + 3, foe("Ash")).write()
    assert [r["t"] for r in find(desk, action="kill", opponent="Ash")["results"]] == [3]
    recording.rename(tmp_path / "old")
    assert not find(desk)["results"]


@needs_ffmpeg
def test_import_uses_its_own_attached_log_date_and_revision(desk, media, tmp_path):
    desk.start()
    name = import_video(desk, media)
    CombatLog(desk.logs, T0).kill(T0 + 50, foe("Other")).write()
    assert not find(desk)["results"]
    log = CombatLog(tmp_path, T0).zone(T0 + 1, 529, "Arathi Basin")
    data = log.kill(T0 + 50, foe("Ash")).kill(T0 + 56, foe("Gale")).write().read_bytes()
    sync = attach(desk, name, data).json()["sync"]
    [result] = find(desk, date=name[:10], action="double", zone="AB")["results"]
    assert (result["name"], result["part"], result["t"], result["revision"]) == (name, 0, 10.25, sync["revision"])
    assert not find(desk, opponent="Other")["results"]
    adjusted = edit(desk, name, sync["revision"], video_t=15).json()["sync"]
    assert not find(desk, action="double")["results"]
    [kill] = find(desk, action="kill")["results"]
    assert kill["t"] == 15 and kill["revision"] == adjusted["revision"] != sync["revision"]
    saved = desk.inbox / ".imports" / name[:-4] / "sync.json"
    old = json.loads(saved.read_text())
    del old["snapshot"]["evidence"]
    saved.write_text(json.dumps(old))
    assert not find(desk)["results"]
    assert edit(desk, name, adjusted["revision"]).status == 200
    assert not find(desk)["results"]
