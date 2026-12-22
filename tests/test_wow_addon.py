"""Run PYTHONPATH=src python tests/test_wow_addon.py for the Lua 5.1 round trip."""

from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

from pepite.games.wow.addon import enrich

START = 1797800000
SAVE = """PepiteRun = 2
PepiteEvents = {
    "1|1797800000|1|1|125|Ember|1|Durotar|tag|privé%7C%22%5C%25", -- [1]
    "1|1797800000|1|2|125|Ember|1|Durotar|tag|", -- [2]
    "1|1797800000|1|3|1500|Ember|1|Durotar|duel_win|Ember|Ash", -- [3]
    "1|1797800000|1|4|3000|Ember|1|Durotar|duel_win|Ash|Ember", -- [4]
    "1|1797800000|1|5|9000|Ember|489|Warsong Gulch|flag_capture|Ash|Alliance", -- [5]
    "1|1797800000|1|6|9000|Ember|489|Warsong Gulch|score_change|Horde|1|2", -- [6]
    "1|1797800000|1|7|20000|Ember|489|Warsong Gulch|match|15000|win|2|1|8|7123|", -- [7]
    "1|1797800040|2|1|0|Ember|489|Warsong Gulch|tag|", -- [8]
}
"""


def write(folder, text=SAVE, account="Private"):
    path = folder / "WTF" / "Account" / account / "SavedVariables" / "Pepite.lua"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


def check_game(folder):
    duel = enrich(folder, START + 0.125, 4.875, None)
    assert duel["player"] == "Ember"
    assert duel["context"] == {"zone": "Durotar", "zone_id": 1, "activity": "duel",
                               "players": {"Ash": {}, "Ember": {}}}
    assert duel["sources"]["addon"]["kind"] == "addon"
    first, second, win, loss = duel["events"]
    assert first["type"] == second["type"] == "tag" and first["t"] == second["t"] == 0
    assert first["id"] != second["id"]
    assert (win["type"], win["actor"], win["target"], win["t"]) == ("duel_win", "Ember", "Ash", 1.375)
    assert (loss["type"], loss["actor"], loss["target"]) == ("duel_win", "Ash", "Ember")
    assert "privé" not in str(duel) and "Private" not in str(duel)
    assert enrich(folder, START, 0.125, None) is None

    match = enrich(folder, START + 5, 5, None)
    assert match["context"]["match"] == {"result": "win", "source": "addon", "deaths": 1,
                                         "killing_blows": 2, "honorable_kills": 8, "damage": 7123}
    capture, score = match["events"]
    assert (capture["type"], capture["actor"], capture["flag"]) == ("flag_capture", "Ash", "Alliance")
    assert (score["type"], score["team"], score["before"], score["after"]) == ("score_change", "Horde", 1, 2)
    assert "actor" not in score and capture["t"] == score["t"] == 4
    assert enrich(folder, START + 19, 1, None)["events"] == []
    assert enrich(folder, START + 20, 20, None) is None
    tag, = enrich(folder, START + 40, 1, None)["events"]
    assert tag["id"] != first["id"]


def test_addon_only(tmp_path):
    write(tmp_path)
    check_game(tmp_path)


def test_late_reload_joins_once_by_name_map_and_time(tmp_path):
    log = {"player": "Ember", "context": {"players": {"Ember": {"class": "Mage"}}, "zone_id": 489},
           "sources": {"log": {"kind": "combat_log"}}, "states": [],
           "events": [{"t": 9, "id": "log1"}, {"t": 10, "id": "log2"}]}
    assert enrich(tmp_path, START, 12, log) is log
    assert "addon" not in log["sources"]
    write(tmp_path, SAVE.replace("Ember", "Someone"), "Other")
    assert enrich(tmp_path, START, 12, None)["player"] == "Someone"
    assert enrich(tmp_path, START, 12, log) is log and len(log["events"]) == 2
    write(tmp_path)
    assert enrich(tmp_path, START, 12, None) is None
    result = enrich(tmp_path, START, 12, log)
    assert result["context"]["players"] == {"Ember": {"class": "Mage"}, "Ash": {}}
    assert result["context"]["zone"] == "Warsong Gulch"
    assert result["context"]["match"]["result"] == "win"
    ids = [e["id"] for e in result["events"]]
    assert len(set(ids)) == 4 and ids[0] == "log1" and ids[-1] == "log2"
    assert [e["id"] for e in enrich(tmp_path, START, 12, result)["events"]] == ids
    assert enrich(tmp_path, START + 9, 1, None) is None


def test_safe_saved_variables_subset(tmp_path):
    text = """\ufeffPepiteEvents =
{
    print("never execute")
    "2|1797800000|1|1|0|Étoile|0|Forêt|tag|new version",
    "1|1797800000|1|2|0|Étoile|0|Forêt|duel_win|Ash|Snow",
    "1|1797800000|1|3|0|Étoile|0|Forêt|duel_win|Étoile|Player-123",
    "1|1797800000|1|4|NaN|Étoile|0|Forêt|tag|",
    "1|1797800000|1|5|0|Étoile|0|Forêt|flag_capture|Ash|Horde",
    "1|1797800000|1|6|0|Étoile|489|Warsong Gulch|score_change|Alliance|0|0",
    "1|1797800000|1|7|55|Étoile|489|Warsong Gulch|match|500|win|9|1|||",
    [8] = "1|1797800000|1|8|125|Étoile|0|Forêt|tag|secret",
    "1|1797800000|1|8|125|Étoile|0|Forêt|tag|secret",
}
OtherAddon = {
    "1|1797800000|1|9|125|Étoile|0|Forêt|tag|",
}
"""
    path = write(tmp_path, text.replace("\n", "\r\n"))
    result = enrich(tmp_path, START, 5, None)
    assert result["player"] == "Étoile" and result["context"]["zone_id"] == 0
    assert [event["type"] for event in result["events"]] == ["tag"]
    assert "secret" not in str(result)
    path.write_bytes(b"\xff")
    assert enrich(tmp_path, START, 5, None) is None
    write(tmp_path, SAVE[:-2])
    assert enrich(tmp_path, START, 5, None) is None


def test_unknown_scorer_and_ambiguous_match(tmp_path):
    write(tmp_path, """PepiteEvents = {
"1|1797800000|1|1|9000|Ember|489|Warsong Gulch|score_change|Horde|0|1",
"1|1797800000|1|2|20000|Ember|489|Warsong Gulch|match|15000|loss|0|1|||",
"1|1797800000|1|3|40000|Ember|489|Warsong Gulch|match|15000|win|0|1|||",
}
""")
    data = enrich(tmp_path, START, 50, None)
    assert "match" not in data["context"]
    assert [event["type"] for event in data["events"]] == ["score_change"]
    assert enrich(tmp_path, START + 22, 1, None) is None
    assert enrich(tmp_path, START + 10, 1, None)["context"]["match"]["result"] == "loss"


if __name__ == "__main__":
    save = subprocess.check_output(["lua5.1", "tests/wow_addon.lua"], text=True)
    with TemporaryDirectory() as directory:
        write(Path(directory), save)
        check_game(Path(directory))
    print("Pépite Lua 5.1 save and Python timeline passed")
