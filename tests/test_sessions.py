"""Sessions, parts, splits and tags, as the page gets them."""

import json
import sys
import time

import conftest
from conftest import SKEW, START, T0, CombatLog, foe, folder_size, make_session, session_name

NAME = session_name(START)
UNEVEN = (6.0, 7.0, 5.0, 6.0, 6.0, 4.0)  # pieces start at 0, 6, 13, 18, 24, 30; 34 s in all


def test_empty_folder(desk):
    state = desk.get("/api/state").json()
    assert state["sessions"] == [] and state["clips"] == [] and state["live"] == ""
    assert state["inbox"] == str(desk.inbox)
    assert state["disk"] == {"used": 0, "kept": 0, "cap": 120 * 1024 ** 3, "rate": None}


def test_a_finished_session_is_one_part(desk):
    d = make_session(desk.root, UNEVEN)
    [s] = desk.get("/api/state").json()["sessions"]
    assert (s["name"], s["kind"], s["live"], s["duration"]) == (NAME, "hls", False, 34.0)
    assert s["size"] == folder_size(d)
    [p] = s["parts"]
    assert {k: p[k] for k in ("part", "first", "end", "offset", "duration", "live")} == {
        "part": 0, "first": 0, "end": 6, "offset": 0.0, "duration": 34.0, "live": False}


def test_state_lists_the_recorded_game(desk):
    make_session(desk.root, game="wow")
    [s] = desk.get("/api/state").json()["sessions"]
    assert s["game"] == {"id": "wow", "title": "World of Warcraft"}


def test_a_session_without_a_game_is_wow(desk):
    make_session(desk.root)
    CombatLog(desk.logs, T0 - 5).kill(T0 + 2, foe("Foe")).write()
    [s] = desk.get("/api/state").json()["sessions"]
    assert s["game"] == {"id": "wow", "title": "World of Warcraft"}
    assert desk.get(f"/api/timeline?name={NAME}&part=0").json()["moments"] == [
        {"t": 2.0, "kind": "kill", "text": "Killed Foe"}]


def test_sessions_with_invalid_game_files_are_wow(desk):
    names = []
    for start, marker in ((START, b""), (START + 3600, b"\xff")):
        d = make_session(desk.root, start=start)
        (d / "game").write_bytes(marker)
        t0 = start + SKEW
        CombatLog(desk.logs, t0 - 5).kill(t0 + 2, foe("Foe")).write()
        names.append(d.name)

    state = desk.get("/api/state")
    assert state.status == 200
    assert {s["name"]: s["game"] for s in state.json()["sessions"]} == {
        name: {"id": "wow", "title": "World of Warcraft"} for name in names}
    for name in names:
        timeline = desk.get(f"/api/timeline?name={name}&part=0")
        assert timeline.status == 200
        assert timeline.json()["moments"] == [{"t": 2.0, "kind": "kill", "text": "Killed Foe"}]


def test_an_unknown_game_lists_and_has_an_empty_timeline(desk):
    make_session(desk.root, game="zzz", tags=(T0 + 3,))
    CombatLog(desk.logs, T0 - 5).kill(T0 + 2, foe("Foe")).write()
    [s] = desk.get("/api/state").json()["sessions"]
    assert s["game"] == {"id": "zzz", "title": "zzz"}
    assert s["parts"][0]["summary"] == {"places": [], "counts": []}
    r = desk.get(f"/api/timeline?name={NAME}&part=0")
    assert r.status == 200 and r.json() == {"game": "zzz", "lanes": [], "moments": [], "tags": [3.0]}


def test_games_lists_each_game_and_its_tables(desk):
    r = desk.get("/api/games")
    assert r.status == 200 and list(r.json()) == ["wow", "cs2"]
    wow = r.json()["wow"]
    assert wow["title"] == "World of Warcraft"
    assert [(lane["id"], lane["label"], lane["type"]) for lane in wow["lanes"]] == [
        ("where", "Where", "spans"), ("bosses", "Bosses", "spans"), ("group", "Group", "spans"),
        ("action", "Action", "heat")]
    assert [k["id"] for k in wow["kinds"]] == [
        "kill", "death", "big", "interrupt", "tag", "hk", "mob", "boss", "zone"]
    assert [k["chip"]["label"] for k in wow["kinds"] if k.get("chip")] == [
        "Kills", "Deaths", "Big hits", "Interrupts", "Bosses"]


def test_state_skips_unlabeled_places(desk, monkeypatch):
    make_session(desk.root, game="synthetic")
    serve = """
from pepite.cli import main
from pepite.games import GAMES, Game, Places, SpanKind, Spans

class Timeline:
    def build(self, t0, dur):
        return {"lanes": {"where": [
            {"a": 0.0, "b": 10.0, "kind": "arena"},
            {"a": 10.0, "b": 20.0, "kind": "lobby", "label": "Lobby"},
        ]}, "moments": []}

where = Spans("where", "Where", (
    SpanKind("arena", lambda span: "Arena", "red"),
    SpanKind("lobby", lambda span: "Lobby", "blue", minor=True),
), places=Places("Between places"))
GAMES["synthetic"] = Game("synthetic", "Synthetic", lambda cfg: (), lambda cfg: "",
                          lambda cfg: Timeline(), lanes=(where,))
main()
"""
    monkeypatch.setattr(conftest, "SERVE", [sys.executable, "-c", serve, "serve"])

    state = desk.get("/api/state")
    assert state.status == 200
    [session] = state.json()["sessions"]
    assert session["parts"][0]["summary"] == {"places": [{"name": "Lobby", "n": 1}], "counts": []}


def test_state_lists_clips_with_malformed_count_fields(desk):
    make_session(desk.root)
    desk.inbox.mkdir()
    sidecars = {
        "bad-events": {"events": [0]},
        "bad-game": {"game": {}, "events": [{"kind": "kill"}]},
        "bad-event-list": {"events": 10},
        "mixed-events": {"events": [0, {"kind": "kill"}]},
    }
    for name, meta in sidecars.items():
        file = f"{name}.mp4"
        (desk.inbox / file).touch()
        (desk.inbox / f"{name}.json").write_text(json.dumps({"file": file, **meta}))
    state = desk.get("/api/state")
    assert state.status == 200
    assert state.json()["sessions"][0]["name"] == NAME
    assert {c["file"]: c["summary"]["counts"] for c in state.json()["clips"]} == {
        "bad-events.mp4": [],
        "bad-game.mp4": [],
        "bad-event-list.mp4": [],
        "mixed-events.mp4": [{"n": 1, "one": "kill", "many": "kills"}],
    }
    (desk.inbox / "not-an-object.json").write_text("[]")
    (desk.inbox / "bad-file.json").write_text('{"file": null}')
    assert desk.get("/api/state").json()["clips"] == state.json()["clips"]


def test_newest_session_first_and_other_files_ignored(desk):
    make_session(desk.root, start=START)
    make_session(desk.root, start=START + 3600)
    (desk.root / "notes.txt").write_text("not a session")
    (desk.root / session_name(START + 7200)).mkdir()  # named, but nothing recorded in it yet
    names = [s["name"] for s in desk.get("/api/state").json()["sessions"]]
    assert names == [session_name(START + 3600), NAME]


def test_splits_cut_a_session_into_parts(desk):
    make_session(desk.root, UNEVEN, splits=(2, 4, 9), tags=(T0 + 1, T0 + 14, T0 + 15, T0 + 33))
    [s] = desk.get("/api/state").json()["sessions"]
    assert s["tags"] == 4
    assert [(p["part"], p["first"], p["end"], p["offset"], p["duration"], p["tags"]) for p in s["parts"]] == [
        (0, 0, 2, 0.0, 13.0, 1),
        (1, 2, 4, 13.0, 11.0, 2),
        (2, 4, 6, 24.0, 10.0, 1),  # the split at piece 9 is past the end of a finished session
    ]


def test_part_info_is_in_part_seconds(desk):
    make_session(desk.root, UNEVEN, splits=(2, 4))
    info = desk.get(f"/api/part?name={NAME}&part=1").json()
    assert info == {"url": f"/s/{NAME}/part1.m3u8", "first": 2, "starts": [0.0, 5.0], "duration": 11.0,
                    "live": False, "offset": 13.0, "t0": info["t0"]}
    assert abs(info["t0"] - (T0 + 13.0)) < 1e-3
    assert desk.get(f"/api/part?name={NAME}&part=7").status == 404


def test_recording_start_falls_back_to_the_folder_name(desk):
    make_session(desk.root, UNEVEN, skew=90)  # pieces touched long after: their write time says nothing
    assert desk.get(f"/api/part?name={NAME}&part=0").json()["t0"] == START


def test_part_playlist(desk):
    make_session(desk.root, UNEVEN, splits=(2, 4))
    r = desk.get(f"/s/{NAME}/part1.m3u8")
    assert r.headers["Content-Type"] == "application/vnd.apple.mpegurl"
    assert r.body.decode() == "\n".join([
        "#EXTM3U", "#EXT-X-VERSION:7", "#EXT-X-TARGETDURATION:8", "#EXT-X-MEDIA-SEQUENCE:2",
        "#EXT-X-PLAYLIST-TYPE:EVENT", "#EXT-X-INDEPENDENT-SEGMENTS", '#EXT-X-MAP:URI="init.mp4"',
        "#EXTINF:5.000000,", "seg00002.m4s", "#EXTINF:6.000000,", "seg00003.m4s", "#EXT-X-ENDLIST", ""])


def test_pieces_are_served_with_ranges(desk):
    d = make_session(desk.root)
    whole = desk.get(f"/s/{NAME}/seg00001.m4s")
    assert whole.status == 200 and whole.body == (d / "seg00001.m4s").read_bytes()
    assert whole.headers["Content-Type"] == "video/iso.segment"
    part = desk.get(f"/s/{NAME}/seg00001.m4s", Range="bytes=10-19")
    assert part.status == 206 and part.body == b"B" * 10
    assert part.headers["Content-Range"] == "bytes 10-19/1000"
    tail = desk.get(f"/s/{NAME}/init.mp4", Range="bytes=-30")
    assert tail.status == 206 and len(tail.body) == 30


def test_only_session_files_are_served(desk):
    d = make_session(desk.root, tags=(T0 + 1,))
    (desk.root / "secret.txt").write_text("no")
    for path in (f"/s/{NAME}/tags", f"/s/{NAME}/index.m3u8", f"/s/{NAME}/../secret.txt", "/s/secret.txt",
                 f"/s/{NAME}/seg99999.m4s", "/api/part?name=../etc&part=0", "/clip/..%2Fsecret.txt", "/nope"):
        assert desk.get(path).status == 404, path
    assert d.is_dir()


def test_the_page_and_player_are_served(desk):
    page = desk.get("/")
    assert page.status == 200 and page.headers["Content-Type"].startswith("text/html") and b"<video" in page.body
    assert desk.get("/hls.min.js").status == 200
    assert desk.get("/main.js").headers["Content-Type"] == "text/javascript"
    assert desk.get("/style.css").headers["Content-Type"] == "text/css"
    assert b"/workspace.css" in page.body and desk.get("/workspace.css").headers["Content-Type"] == "text/css"
    assert desk.get("/server.py").status == 404


def live_session(desk, age=20.0, pieces=3):
    start = float(int(time.time() - age))
    d = make_session(desk.root, (6.0,) * pieces, start=start, closed=False)
    (desk.root / ".live").write_text(d.name + "\n")
    return d, start


def test_the_session_being_recorded_is_live(desk):
    d, _ = live_session(desk)
    state = desk.get("/api/state").json()
    assert state["live"] == d.name
    [s] = state["sessions"]
    assert s["live"] and [p["live"] for p in s["parts"]] == [True]
    assert "#EXT-X-ENDLIST" not in desk.get(f"/s/{d.name}/part0.m3u8").body.decode()
    assert desk.get(f"/api/part?name={d.name}&part=0").json()["live"] is True


def test_split_starts_a_part_at_the_piece_in_progress(desk):
    d, _ = live_session(desk)
    assert desk.post("/api/split").json() == {"name": d.name, "part": 1}
    assert (d / "splits").read_text() == "3\n"
    again = desk.post("/api/split")
    assert again.status == 500 and again.json() == {"error": "a new part just started"}
    parts = desk.get("/api/state").json()["sessions"][0]["parts"]
    assert [(p["first"], p["end"], p["offset"], p["duration"], p["live"]) for p in parts] == [
        (0, 3, 0.0, 18.0, False), (3, 3, 18.0, 0, True)]


def test_split_and_tag_need_a_recording(desk):
    make_session(desk.root)
    for path in ("/api/split", "/api/tag"):
        r = desk.post(path)
        assert r.status == 500 and r.json() == {"error": "nothing is recording"}


def test_tag_marks_now_in_the_live_session(desk):
    d, start = live_session(desk, age=20.0)
    (d / "splits").write_text("2\n")  # part 1 starts 12 s in
    before = time.time()
    r = desk.post("/api/tag").json()
    after = time.time()
    assert (r["name"], r["part"], r["count"]) == (d.name, 1, 1)
    assert before - (start + SKEW) - 12 - 0.01 <= r["t"] <= after - (start + SKEW) - 12 + 0.01
    [stamp] = (d / "tags").read_text().split()
    assert before - 0.01 <= float(stamp) <= after + 0.01
    assert desk.post("/api/tag").json()["count"] == 2


def test_disk_room_before_each_session_is_deleted(desk):
    desk.cap_gb = str(250_000 / 1024 ** 3)
    old = make_session(desk.root, (6.0,) * 101, start=START)  # over 10 minutes: counts towards the rate
    new = make_session(desk.root, (6.0,) * 5, start=START + 3600)
    state = desk.get("/api/state").json()
    used = folder_size(old) + folder_size(new)
    assert state["disk"]["used"] == used and state["disk"]["cap"] == 250_000
    assert abs(state["disk"]["rate"] - folder_size(old) / 606.0 * 3600) < 1e-6
    room = {s["name"]: s["room"] for s in state["sessions"]}
    # the oldest goes when the folder is full; the next one only after the oldest's space is used too
    assert room == {old.name: 250_000 - used, new.name: 250_000 - used + folder_size(old)}


def test_desktop_shortcut_opens_quick_clipper(monkeypatch):
    from pepite import cli

    opened = []
    monkeypatch.setenv("PEPITE_PORT", "23456")
    monkeypatch.setattr(cli, "ensure", lambda cfg: None)
    monkeypatch.setattr(cli.sys, "argv", ["pepite", "open"])
    monkeypatch.setattr(cli.subprocess, "run", opened.append)
    cli.main()
    assert opened == [["xdg-open", "http://127.0.0.1:23456/#quick"]]
