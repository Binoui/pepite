"""CS2's timelines and clip sidecars, through the same HTTP routes the page uses."""

import json
import os

import pytest

from conftest import START, T0, Events, make_session, needs_ffmpeg, session_name, use_media

NAME = session_name(START)


def timeline(desk, part=0):
    response = desk.get(f"/api/timeline?name={NAME}&part={part}")
    assert response.status == 200, response.body
    return response.json()


def test_full_session(desk):
    session = make_session(desk.root, game="cs2", tags=(T0 + 12,))
    events = Events(session).add(T0, "map", name="de_mirage")
    events.add(T0 + 1, "round", number=1, phase="freezetime")
    events.add(T0 + 2, "round", number=1, phase="live")
    for i, second in enumerate((3, 5, 7, 9, 11)):
        events.add(T0 + second, "kill", weapon="weapon_ak47", headshot=i == 0)
    events.add(T0 + 13, "bomb", state="planted")
    events.add(T0 + 14, "round", number=1, phase="over", result="won")
    events.add(T0 + 15, "round", number=2, phase="live")
    events.add(T0 + 17, "death")
    events.add(T0 + 19, "bomb", state="exploded")
    events.add(T0 + 20, "round", number=2, phase="over", result="lost")
    events.add(T0 + 25, "map", name="de_nuke")
    events.add(T0 + 26, "round", number=1, phase="live")
    events.add(T0 + 27, "kill", weapon=None, headshot=None).write()

    tl = timeline(desk)
    assert tl["game"] == "cs2" and tl["tags"] == [12.0]
    assert tl["lanes"] == [
        {"id": "map", "spans": [
            {"a": 0.0, "b": 25.0, "kind": "map", "label": "de_mirage", "tip": "de_mirage"},
            {"a": 25.0, "b": 36.0, "kind": "map", "label": "de_nuke", "tip": "de_nuke"}]},
        {"id": "rounds", "spans": [
            {"a": 1.0, "b": 14.0, "kind": "won", "label": "1", "tip": "Round 1 · Won"},
            {"a": 15.0, "b": 20.0, "kind": "lost", "label": "2", "tip": "Round 2 · Lost"},
            {"a": 26.0, "b": 36.0, "kind": "open", "label": "1", "tip": "Round 1 · Open"}]},
    ]
    assert tl["moments"] == [
        {"t": 3.0, "kind": "kill", "text": "Kill · AK47 · Headshot"},
        {"t": 5.0, "kind": "kill", "text": "2 kills · AK47", "multi": 2},
        {"t": 7.0, "kind": "kill", "text": "3 kills · AK47", "multi": 3},
        {"t": 9.0, "kind": "kill", "text": "4 kills · AK47", "multi": 4},
        {"t": 11.0, "kind": "kill", "text": "Ace · AK47", "multi": 5},
        {"t": 13.0, "kind": "bomb", "text": "Bomb planted"},
        {"t": 17.0, "kind": "death", "text": "You died"},
        {"t": 19.0, "kind": "bomb", "text": "Bomb exploded"},
        {"t": 27.0, "kind": "kill", "text": "Kill"},
    ]
    tables = desk.get("/api/games").json()["cs2"]
    assert [lane["label"] for lane in tables["lanes"]] == ["Map", "Rounds"]
    assert [kind["id"] for kind in tables["kinds"]] == ["kill", "tag", "death", "bomb"]


def test_part_clips_spans_and_keeps_a_rounds_streak(desk):
    session = make_session(desk.root, game="cs2", splits=(2,))
    events = Events(session).add(T0, "map", name="de_mirage")
    events.add(T0 + 10, "round", number=1, phase="live")
    events.add(T0 + 11, "kill", weapon="weapon_ak47", headshot=False)
    events.add(T0 + 21, "kill", weapon="weapon_ak47", headshot=False)
    events.add(T0 + 22, "round", number=1, phase="over", result="won").write()

    first, second = timeline(desk), timeline(desk, 1)
    assert [(x["a"], x["b"]) for lane in first["lanes"] for x in lane["spans"]] == [(0.0, 12.0), (10.0, 12.0)]
    assert [(x["a"], x["b"]) for lane in second["lanes"] for x in lane["spans"]] == [(0.0, 24.0), (0.0, 10.0)]
    assert [moment["t"] for moment in first["moments"]] == [11.0]
    assert second["moments"] == [{"t": 9.0, "kind": "kill", "text": "2 kills · AK47", "multi": 2}]


def test_cut_line_can_finish_between_requests(desk):
    session = make_session(desk.root, game="cs2")
    events = Events(session).add(T0, "map", name="de_mirage")
    events.add(T0 + 2, "kill", weapon=None, headshot=False)
    events.add(T0 + 3, "future-kind")
    path = events.write()
    with path.open("ab") as file:
        file.write(b'invalid\n[]\n{"kind":"death"}\n')
        file.write(f'{{"at":{T0 + 4},"kind":"dea'.encode())
    written = path.stat()

    assert [m["kind"] for m in timeline(desk)["moments"]] == ["kill"]
    with path.open("ab") as file:
        file.write(b'th"}\n')
    os.utime(path, ns=(written.st_atime_ns, written.st_mtime_ns))
    assert [m["kind"] for m in timeline(desk)["moments"]] == ["kill", "death"]


def test_summary_names_the_map_and_counts_kills(desk):
    session = make_session(desk.root, game="cs2")
    events = Events(session).add(T0, "map", name="de_mirage")
    events.add(T0 + 1, "round", number=1, phase="live")
    events.add(T0 + 2, "kill", weapon="weapon_ak47", headshot=False)
    events.add(T0 + 3, "kill", weapon="weapon_ak47", headshot=False)
    events.add(T0 + 4, "death").add(T0 + 5, "bomb", state="defused").write()

    [item] = desk.get("/api/state").json()["sessions"]
    assert item["game"] == {"id": "cs2", "title": "Counter-Strike 2"}
    assert item["parts"][0]["summary"] == {"places": [{"name": "de_mirage", "n": 1}], "counts": [
        {"n": 2, "one": "kill", "many": "kills"}, {"n": 1, "one": "multi-kill", "many": "multi-kills"}]}


def test_no_events_file_leaves_empty_lanes(desk):
    make_session(desk.root, game="cs2")
    assert timeline(desk) == {"game": "cs2", "lanes": [
        {"id": "map", "spans": []}, {"id": "rounds", "spans": []}], "moments": [], "tags": []}


@needs_ffmpeg
def test_export_writes_cs2_moments_in_clip_seconds(desk, media):
    session = use_media(media, desk.root, game="cs2")
    events = Events(session).add(T0, "round", number=1, phase="live")
    events.add(T0 + 4.2, "kill", weapon="weapon_ak47", headshot=True)
    events.add(T0 + 12.2, "kill", weapon="weapon_glock", headshot=False)
    events.add(T0 + 23, "death").write()

    response = desk.post("/api/export", {"name": NAME, "start": 1.5, "end": 21.5, "label": "Two kills"})
    assert response.status == 200, response.body
    meta = response.json()
    sidecar = json.loads((desk.inbox / meta["file"]).with_suffix(".json").read_text())
    assert sidecar == meta and sidecar["game"] == "cs2"
    assert not (desk.inbox / meta["file"]).with_suffix(".pepite.json").exists()
    first, second = sidecar["events"]
    assert first == {"kind": "kill", "weapon": "weapon_ak47", "headshot": True, "t": pytest.approx(3.2, abs=0.1)}
    assert second == {"kind": "kill", "weapon": "weapon_glock", "headshot": False,
                      "multi": 2, "t": pytest.approx(11.2, abs=0.1)}


def test_closed_round_without_result_is_not_open(desk):
    session = make_session(desk.root, game="cs2")
    events = Events(session).add(T0, "map", name="de_mirage")
    events.add(T0 + 1, "round", number=1, phase="live")
    events.add(T0 + 8, "round", number=1, phase="over")
    events.add(T0 + 10, "round", number=2, phase="live")
    events.add(T0 + 18, "round", number=3, phase="live").write()

    rounds = next(lane["spans"] for lane in timeline(desk)["lanes"] if lane["id"] == "rounds")
    assert rounds == [
        {"a": 1.0, "b": 8.0, "kind": "over", "label": "1", "tip": "Round 1"},
        {"a": 10.0, "b": 18.0, "kind": "over", "label": "2", "tip": "Round 2"},
        {"a": 18.0, "b": 36.0, "kind": "open", "label": "3", "tip": "Round 3 · Open"},
    ]
    tables = desk.get("/api/games").json()["cs2"]
    round_kinds = next(lane["kinds"] for lane in tables["lanes"] if lane["id"] == "rounds")
    assert round_kinds["over"]["fill"] != round_kinds["open"]["fill"]


@needs_ffmpeg
def test_lone_surrogate_event_is_skipped_and_clip_exports(desk, media):
    session = use_media(media, desk.root, game="cs2")
    path = Events(session).add(T0, "map", name="de_mirage").add(T0 + 1, "round", number=1, phase="live").write()
    with path.open("ab") as file:
        file.write((json.dumps({"at": T0 + 4.2, "kind": "kill", "weapon": "weapon_ak47", "headshot": True}) + "\n").encode())
        file.write(f'{{"at":{T0 + 8.0},"kind":"kill","weapon":"\\ud800","headshot":false}}\n'.encode())
        file.write((json.dumps({"at": T0 + 12.2, "kind": "kill", "weapon": "weapon_glock", "headshot": False}) + "\n").encode())

    assert timeline(desk)["moments"] == [
        {"t": 4.2, "kind": "kill", "text": "Kill · AK47 · Headshot"},
        {"t": 12.2, "kind": "kill", "text": "2 kills · GLOCK", "multi": 2},
    ]
    response = desk.post("/api/export", {"name": NAME, "start": 1.5, "end": 21.5, "label": "Surrogate test"})
    assert response.status == 200, response.body
    meta = response.json()
    sidecar = json.loads((desk.inbox / meta["file"]).with_suffix(".json").read_text(encoding="utf-8"))
    assert sidecar == meta
    assert [e["weapon"] for e in sidecar["events"]] == ["weapon_ak47", "weapon_glock"]


def test_kills_after_round_over_keep_streak_until_next_round_or_map(desk):
    session = make_session(desk.root, game="cs2")
    events = Events(session).add(T0, "map", name="de_mirage")
    events.add(T0 + 1, "round", number=1, phase="freezetime")
    events.add(T0 + 2, "round", number=1, phase="live")
    for second in (3, 5, 7, 9):
        events.add(T0 + second, "kill", weapon="weapon_ak47", headshot=False)
    events.add(T0 + 10, "bomb", state="exploded")
    events.add(T0 + 10.5, "round", number=1, phase="over", result="won")
    events.add(T0 + 12, "kill", weapon="weapon_ak47", headshot=True)
    events.add(T0 + 13, "death")
    events.add(T0 + 15, "round", number=2, phase="live")
    events.add(T0 + 17, "kill", weapon="weapon_awp", headshot=False)
    events.add(T0 + 18, "round", number=2, phase="over", result="lost")
    events.add(T0 + 19, "kill", weapon="weapon_awp", headshot=False)
    events.add(T0 + 21, "map")
    events.add(T0 + 22, "kill", weapon="weapon_deagle", headshot=False).write()

    tl = timeline(desk)
    rounds = next(lane["spans"] for lane in tl["lanes"] if lane["id"] == "rounds")
    assert rounds == [
        {"a": 1.0, "b": 10.5, "kind": "won", "label": "1", "tip": "Round 1 · Won"},
        {"a": 15.0, "b": 18.0, "kind": "lost", "label": "2", "tip": "Round 2 · Lost"},
    ]
    assert tl["moments"] == [
        {"t": 3.0, "kind": "kill", "text": "Kill · AK47"},
        {"t": 5.0, "kind": "kill", "text": "2 kills · AK47", "multi": 2},
        {"t": 7.0, "kind": "kill", "text": "3 kills · AK47", "multi": 3},
        {"t": 9.0, "kind": "kill", "text": "4 kills · AK47", "multi": 4},
        {"t": 10.0, "kind": "bomb", "text": "Bomb exploded"},
        {"t": 12.0, "kind": "kill", "text": "Ace · AK47 · Headshot", "multi": 5},
        {"t": 13.0, "kind": "death", "text": "You died"},
        {"t": 17.0, "kind": "kill", "text": "Kill · AWP"},
        {"t": 19.0, "kind": "kill", "text": "2 kills · AWP", "multi": 2},
        {"t": 22.0, "kind": "kill", "text": "Kill · DEAGLE"},
    ]


def test_map_end_closes_map_and_open_round_leaving_between_maps_gap(desk):
    session = make_session(desk.root, game="cs2")
    events = Events(session).add(T0, "map", name="de_mirage")
    events.add(T0 + 1, "round", number=1, phase="live")
    events.add(T0 + 6, "round", number=1, phase="over", result="won")
    events.add(T0 + 8, "round", number=2, phase="live")
    events.add(T0 + 12, "map")
    events.add(T0 + 15, "map", name=None)
    events.add(T0 + 22, "map", name="de_nuke")
    events.add(T0 + 24, "round", number=1, phase="live").write()

    tl = timeline(desk)
    assert tl["lanes"] == [
        {"id": "map", "spans": [
            {"a": 0.0, "b": 12.0, "kind": "map", "label": "de_mirage", "tip": "de_mirage"},
            {"a": 22.0, "b": 36.0, "kind": "map", "label": "de_nuke", "tip": "de_nuke"}]},
        {"id": "rounds", "spans": [
            {"a": 1.0, "b": 6.0, "kind": "won", "label": "1", "tip": "Round 1 · Won"},
            {"a": 8.0, "b": 12.0, "kind": "over", "label": "2", "tip": "Round 2"},
            {"a": 24.0, "b": 36.0, "kind": "open", "label": "1", "tip": "Round 1 · Open"}]},
    ]
