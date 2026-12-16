from conftest import T0, CombatLog, foe
from pepite.games.wow.sync import Snapshot


def test_match_preserves_streaks_and_ranks_crits_inside_video(tmp_path):
    log = CombatLog(tmp_path, T0 - 20).zone(T0 - 18, 30, "Alterac Valley")
    log.hit(T0 - 15, 99999, crit=True).kill(T0 - 5, foe("Ash")).kill(T0 + 1, foe("Ember"))
    for i in range(20):
        log.hit(T0 + 2 + i, 1000 + i, crit=True)
    log.boss(T0 + 20, T0 + 25, "Oggleflint")
    snapshot = Snapshot.parse(log.write().read_bytes().splitlines())
    assert [a["text"] for a in snapshot.choices()] == ["Killed Ash", "Killed Ember", "Boss down: Oggleflint"]
    pair = snapshot.match(2, 25, 30)
    built = pair.build(0, 30)
    assert built["moments"] == [
        {"t": 1, "kind": "kill", "who": "Ember", "multi": 2},
        {"t": 21, "kind": "big", "who": "Frostbolt", "amount": 1019},
        {"t": 25, "kind": "boss", "who": "Oggleflint"},
    ]
    assert built["lanes"]["where"] == [{"a": 0, "b": 25, "kind": "bg", "label": "Alterac Valley"}]
    assert built["lanes"]["bosses"] == [{"a": 20, "b": 25, "kind": "killed", "label": "Oggleflint"}]
    assert pair.build(25, 2)["moments"] == [{"t": 0, "kind": "boss", "who": "Oggleflint"}]
