import json
from pathlib import Path

import pytest

from conftest import ADVANCED, ME, T0, CombatLog, foe, friend, unit
from pepite.games.wow.sync import Snapshot
from pepite.games.wow.timeline import CombatLogs

ASH = foe("Ash")
NIL = "0000000000000000,nil,0x80000000,0x80000000"


def test_spell_evidence_keeps_source_order_and_the_subject_of_hp(desk):
    me, ash = unit(ME), unit(ASH)
    log = CombatLog(desk.logs, T0 - 20).zone(T0 - 12, 1, "Durotar")
    log.add(T0, f'SPELL_CAST_START,{me},{NIL},18809,"Pyroblast",0x4')
    log.add(T0 + 1, f'SPELL_CAST_SUCCESS,{me},{ash},18809,"Pyroblast",0x4,{ME[0]},{ADVANCED}')
    log.add(T0 + 2, f'SPELL_MISSED,{me},{ash},18809,"Pyroblast",0x4,REFLECT,nil,ST')
    log.add(T0 + 2, f'SPELL_AURA_APPLIED,{ash},{me},12826,"Polymorph",0x40,DEBUFF')
    log.add(T0 + 3, f'SPELL_PERIODIC_DAMAGE,{me},{me},18809,"Pyroblast",0x4,{ME[0]},{ADVANCED},'
                    '90,90,-1,4,0,0,10,nil,nil,nil,ST')
    log.add(T0 + 3, f'SPELL_AURA_BROKEN_SPELL,{me},{me},12826,"Polymorph",0x40,18809,"Pyroblast",4,DEBUFF')
    log.add(T0 + 3, f'SPELL_AURA_REMOVED,{ash},{me},12826,"Polymorph",0x40,DEBUFF')
    log.add(T0 + 4, f'SPELL_CAST_FAILED,{me},{ash},116,"Frostbolt",0x10,"Interrupted"')
    log.interrupt(T0 + 4.0002, ASH).hit(T0 + 5, 800, crit=True, target=ASH)
    log.kill(T0 + 6, ASH).died(T0 + 6, ASH).died(T0 + 7, foe("Nearby"))
    log.add(T0 + 7, f'UNIT_DIED,{NIL},{me},1').died(T0 + 8, ME).died(T0 + 9, ME).write()

    data = CombatLogs(desk.wow).gameplay(T0, 9)
    assert data["player"] == "Me"
    assert set(data["context"]["players"]) == {"Me", "Ash"}
    assert data["context"]["zone"] == "Durotar" and data["context"]["zone_id"] == 1
    assert data["sources"]["log"]["kind"] == "combat_log"
    events = data["events"]
    assert [(e["t"], e["type"]) for e in events] == [
        (0, "cast_start"), (1, "cast_success"), (2, "missed"), (3, "periodic_damage"),
        (3, "aura_broken_spell"), (4, "cast_failed"), (4.0002, "interrupt"), (5, "damage"),
        (6, "killing_blow"), (8, "death")]
    assert "target" not in events[0]
    assert events[1]["actor_hp"] == 3090 and "target_hp" not in events[1]
    assert events[2]["reason"] == "REFLECT"
    assert events[3]["amount"] == 90 and events[3]["absorbed"] == 10 and events[3]["target_hp"] == 3090
    assert events[4]["spell"] == "Polymorph" and events[4]["broken_by"] == "Pyroblast"
    assert events[5]["reason"] == "Interrupted"
    assert events[6]["interrupted"] == "Holy Light" and events[6]["interrupted_id"] == 10329
    assert events[7]["critical"] and events[7]["amount"] == 800 and events[7]["target_hp"] == 3090
    assert events[8]["actor"] == "Me" and events[8]["target"] == "Ash"
    assert events[9]["target"] == "Me"
    [sheep] = data["states"]
    assert (sheep["actor"], sheep["target"], sheep["start"], sheep["end"]) == ("Ash", "Me", 2, 3)
    assert len({r["id"] for r in events + [sheep]}) == len(events) + 1


def test_unchanged_buffs_do_not_bring_bystanders_into_a_later_duel(desk):
    log = CombatLog(desk.logs, T0 - 3000)
    me, friend_unit, ash = unit(ME), unit(friend("Other")), unit(ASH)
    log.add(T0 - 2600, f'SPELL_AURA_APPLIED,{me},{friend_unit},10157,"Arcane Intellect",0x40,BUFF')
    log.add(T0 - 300, f'SPELL_AURA_APPLIED,{friend_unit},{me},1243,"Fortitude",0x2,BUFF')
    log.add(T0 - 1, f'SPELL_AURA_APPLIED,{ash},{me},12826,"Polymorph",0x40,DEBUFF')
    log.interrupt(T0 + 1, ASH).write()
    data = CombatLogs(desk.wow).gameplay(T0, 3)
    assert set(data["context"]["players"]) == {"Me", "Ash"}
    fortitude, sheep = data["states"]
    assert fortitude["spell"] == "Fortitude" and "actor" not in fortitude
    assert sheep["actor"] == "Ash"


@pytest.mark.parametrize("spell,flag", [(301091, "Alliance"), (301089, "Horde")])
def test_flag_carry_spans_the_cut_and_changes_are_clipped(desk, spell, flag):
    logs = CombatLogs(desk.wow)
    me = unit(ME)
    aura = f'{NIL},{me},{spell},"{flag} Flag",0x1,BUFF'
    log = CombatLog(desk.logs, T0 - 110).zone(T0 - 109, 489, "Warsong Gulch")
    log.add(T0 - 100, f"SPELL_AURA_APPLIED,{aura}").add(T0 - 1, f"SPELL_AURA_REFRESH,{aura}")
    log.add(T0, f"SPELL_AURA_REFRESH,{aura}").add(T0 + 2, f"SPELL_AURA_APPLIED_DOSE,{aura},2")
    log.add(T0 + 3, f'SPELL_CAST_SUCCESS,{me},{NIL},5024,"Flee",0x1')
    log.add(T0 + 4, f"SPELL_AURA_REMOVED_DOSE,{aura},1")
    log.add(T0 + 5, f"SPELL_AURA_REMOVED,{aura}").write()
    logs.build(T0, 8)
    clip = logs.gameplay(T0, 4)
    assert clip["context"]["activity"] == "battleground"
    assert clip["context"]["items"] == [
        {"item_id": 4984, "name": "Skull of Impending Doom", "source": "log", "spell_id": 5024}]
    [cast] = clip["events"]
    assert cast["type"] == "cast_success" and cast["spell_id"] == 5024
    [carry] = clip["states"]
    assert carry["type"] == "flag_carry" and carry["flag"] == flag and carry["actor"] == "Me"
    assert carry["start"] == 0 and carry["active_before_clip"] and carry["prior_seconds"] == 100
    assert carry["end"] == 4 and carry["open_at_end"]
    assert carry["changes"] == [{"t": 0, "refresh": True}, {"t": 2, "stacks": 2}]
    whole = logs.gameplay(T0 - 110, 120)
    [run] = whole["states"]
    assert run["id"] == carry["id"] and run["start"] == 10 and run["end"] == 115
    assert "open_at_end" not in run and "active_before_clip" not in run
    assert run["changes"][-1] == {"t": 114, "stacks": 1}
    assert [e["type"] for e in whole["events"]] == ["cast_success"]
    assert logs.gameplay(T0 + 5, 1) is None


def test_pair_uses_only_saved_evidence_and_adjusts_with_the_anchor():
    source = Path(__file__).parent / "fixtures" / "wow-v22.txt"
    snapshot = Snapshot.parse(source.read_bytes().splitlines())
    saved = json.loads(json.dumps(vars(snapshot)))
    restored = Snapshot.restore(saved)
    before = snapshot.match(0, 4.25, 30).gameplay(3, 10)
    assert restored.match(0, 4.25, 30).gameplay(3, 10) == before
    assert [(e["t"], e["target"]) for e in before["events"]] == [(1.25, "Ash"), (7.25, "Ember")]
    adjusted = restored.match(0, 7, 30).gameplay(7, 18)
    assert adjusted["events"][0]["id"] == before["events"][0]["id"]
    assert [(e["t"], e["target"]) for e in adjusted["events"]] == [(0, "Ash"), (6, "Ember"), (13, "Gale")]
    assert adjusted["events"][-1]["interrupted"] == "Holy Light"
    del saved["evidence"]
    old = Snapshot.restore(saved).match(0, 7, 30)
    assert old.gameplay(7, 18) is None
    assert old.build(7, 18)["moments"][0]["who"] == "Ash"


def test_snapshot_excludes_roster_chat_ids_and_raw_lines_and_rejects_bad_evidence(tmp_path):
    log = CombatLog(tmp_path, T0).seen(T0 + 1, friend("Private")).kill(T0 + 2, ASH)
    log.add(T0 + 3, f'SPELL_AURA_APPLIED,{NIL},{unit(ME)},301091,"Alliance Flag",0x1,BUFF')
    log.add(T0 + 4, f'CHAT_MSG_PARTY,{unit(ME)},{unit(friend("Private"))},"Secret"')
    log.hit(T0 + 5, 400, target=ASH)
    saved = json.dumps(vars(Snapshot.parse(log.write().read_bytes().splitlines())))
    assert all(s not in saved for s in ("Player-", "Realm", "Private", "Secret", "PARTY_KILL", "AURA_", str(tmp_path)))
    paired = Snapshot.restore(json.loads(saved)).match(0, 1, 10)
    [carry] = paired.gameplay(3, 5)["states"]
    assert carry["prior_seconds"] == 1 and carry["open_at_end"] and carry["end"] == 5
    for series, index, value in ((0, 0, float("nan")), (0, 1, -1), (0, 2, "Unrelated"), (0, 3, "duel_win"),
                                 (0, 5, "Player-1-0000000A"), (0, -1, {"chat": "Secret"}),
                                 (1, 6, 116), (1, -1, {"changes": [[0, 3]]}), (1, -1, {"end": "today"})):
        bad = json.loads(saved)
        bad["evidence"][series][0][index] = value
        with pytest.raises(ValueError):
            Snapshot.restore(bad)


def test_late_lines_finish_an_open_interval_without_duplicate_events(desk):
    data = CombatLogs(desk.wow)
    log = CombatLog(desk.logs, T0 - 20)
    aura = f'{unit(ME)},{unit(ME)},13033,"Ice Barrier",0x10,BUFF'
    log.add(T0 - 1, f"SPELL_AURA_APPLIED,{aura}").kill(T0 + 1, ASH)
    path = log.add(T0 + 2, f"SPELL_AURA_REMOVED,{aura}").write()
    full = path.read_bytes()
    path.write_bytes(full[:-1])
    early = data.gameplay(T0, 3)
    assert early["states"][0]["open_at_end"]
    with path.open("ab") as f:
        f.write(b"\n")
    late = data.gameplay(T0, 3)
    assert early["events"] == late["events"] and len(late["events"]) == 1
    assert late["states"][0]["end"] == 2 and "open_at_end" not in late["states"][0]
    assert early["states"][0]["id"] == late["states"][0]["id"]
    late["events"][0]["target"] = "Changed"
    assert data.gameplay(T0, 3) == CombatLogs(desk.wow).gameplay(T0, 3)


def test_map_changes_reloads_and_multiple_characters_do_not_leak_into_the_cut(desk):
    logs = CombatLogs(desk.wow)
    log = CombatLog(desk.logs, T0 - 100).zone(T0 - 90, 489, "Warsong Gulch")
    log.add(T0 - 89, f'SPELL_AURA_APPLIED,{NIL},{unit(ME)},301091,"Alliance Flag",0x1,BUFF')
    log.zone(T0 - 50, 1, "Durotar")
    log.add(T0 - 12, f'SPELL_AURA_APPLIED,{unit(ME)},{unit(ASH)},116,"Frostbolt",0x10,DEBUFF')
    log.seen(T0 - 10, friend("Other"))
    log.add(T0 - 2, "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,1.60.1,PROJECT_ID,18")
    log.seen(T0 + 1, friend("Other")).hit(T0 + 2, 20, target=ASH)
    alt = ("Player-1-0000000B", "Alt-Realm", ME[2])
    log.add(T0 + 3, f"PARTY_KILL,{unit(alt)},{unit(ASH)},0").write()
    assert logs.gameplay(T0 - 49, 2) is None
    assert logs.gameplay(T0, 2) is None
    clip = logs.gameplay(T0, 3)
    assert clip["player"] == "Me" and "zone" not in clip["context"] and not clip["states"]
    assert logs.gameplay(T0, 4) is None
    assert logs.gameplay(T0 + 3, 1)["player"] == "Alt"


def test_v22_melee_landing_absorption_healing_and_item_lookup(desk):
    me, ash = unit(ME), unit(ASH)
    log = CombatLog(desk.logs, T0 - 20)
    for t, kind, stats in ((1.0, "SWING_DAMAGE", ASH), (1.01, "SWING_DAMAGE_LANDED", ME)):
        log.add(T0 + t, f"{kind},{ash},{me},{stats[0]},{ADVANCED},100,150,-1,1,0,0,50,nil,nil,nil")
    log.add(T0 + 1.01, f'SPELL_ABSORBED,{ash},{me},{me},13033,"Ice Barrier",0x10,50,100,nil')
    log.heal(T0 + 2, 200, over=5)
    log.add(T0 + 3, f'SPELL_DAMAGE,{ash},{me},23097,"Fire Reflector",0x4,{ME[0]},{ADVANCED},'
                    '120,120,-1,4,0,0,0,1,nil,nil,ST')
    log.add(T0 + 4, f'SPELL_CAST_SUCCESS,{me},{NIL},13141,"Gnomish Rocket Boots",0x1').write()
    clip = CombatLogs(desk.wow).gameplay(T0, 5)
    hit, absorbed, heal, reflect, boots = clip["events"]
    assert hit["t"] == 1.01 and hit["spell"] == "Melee" and hit["amount"] == 100
    assert hit["target_hp"] == 3090 and hit["absorbed"] == 50 and "actor_hp" not in hit
    assert absorbed["shield"] == "Ice Barrier" and absorbed["absorbed"] == 50
    assert heal["amount"] == 200 and heal["overheal"] == 5
    assert reflect["critical"] and boots["spell_id"] == 13141
    assert {(i["spell_id"], i["item_id"], i["name"]) for i in clip["context"]["items"]} == {
        (23097, 18638, "Hyper-Radiant Flame Reflector"), (13141, 10724, "Gnomish Rocket Boots")}


def test_explicit_break_without_removal_and_no_advanced_logging(desk):
    log = CombatLog(desk.logs, T0 - 10)
    log.add(T0 - 2, "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,0")
    log.add(T0, f'SPELL_AURA_APPLIED,{unit(ASH)},{unit(ME)},12826,"Polymorph",0x40,DEBUFF')
    log.add(T0 + 1, f'SPELL_AURA_BROKEN_SPELL,{unit(ME)},{unit(ME)},12826,"Polymorph",0x40,18809,"Pyroblast",4,DEBUFF')
    log.add(T0 + 1, f'SPELL_DAMAGE,{unit(ME)},{unit(ASH)},116,"Frostbolt",0x10,225,225,-1,16,0,0,0,nil,nil,nil,ST')
    log.add(T0 + 2, f'SPELL_DAMAGE,{unit(ME)},{unit(ASH)},116,"Frostbolt",0x10,300').write()
    data = CombatLogs(desk.wow).gameplay(T0, 3)
    [sheep] = data["states"]
    assert sheep["actor"] == "Ash" and sheep["end"] == 1
    broken, hit = data["events"]
    assert broken["broken_by_id"] == 18809 and hit["amount"] == 225 and "target_hp" not in hit


def test_separate_files_have_stable_distinct_ids_and_half_open_end(desk):
    CombatLog(desk.logs, T0 - 1).kill(T0 + 1, ASH).kill(T0 + 2, foe("End")).write()
    logs = CombatLogs(desk.wow)
    first, = logs.gameplay(T0, 2)["events"]
    CombatLog(desk.logs, T0 - 2).kill(T0 + 1, foe("Earlier")).write()
    events = logs.gameplay(T0, 2)["events"]
    assert [e["target"] for e in events] == ["Earlier", "Ash"]
    assert events[0]["id"] != events[1]["id"] and events[1] == first
    assert all(e["id"].startswith("log") and "WoWCombatLog" not in e["id"] for e in events)
