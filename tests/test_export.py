"""Cutting clips, thumbnails and the old single-file sessions. These need real footage, so they need ffmpeg."""

import json
import shutil
import subprocess
from concurrent.futures import ThreadPoolExecutor

import pytest

from conftest import RETAG, START, T0, CombatLog, foe, make_session, needs_ffmpeg, session_name, use_media

NAME = session_name(START)
OLD = "2026-11-19_18-00-00.mp4"
OLD_START = START - 26 * 3600
pytestmark = needs_ffmpeg


def length(path) -> float:
    out = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", str(path)],
                         capture_output=True, text=True, check=True).stdout
    return float(out)


def test_export_cuts_a_clip_and_describes_it(desk, media):
    use_media(media, desk.root, splits=(1,))  # part 1 starts 6 s in
    CombatLog(desk.logs, T0 - 5).kill(T0 + 10, foe("Foe")).kill(T0 + 40, foe("Late")).write()
    r = desk.post("/api/export", {"name": NAME, "part": 1, "start": 1.5, "end": 7.2,
                                  "label": "Triple Kill!", "note": "they all jump me"})
    assert r.status == 200, r.body
    meta = r.json()
    clip = desk.inbox / "2026-11-20_triple-kill-1.mp4"
    assert clip.is_file()
    assert json.loads(clip.with_suffix(".json").read_text()) == meta
    assert {k: meta[k] for k in ("file", "session", "game", "part", "start", "end", "session_time", "note")} == {
        "file": clip.name, "session": NAME, "game": "wow", "part": 1, "start": 1.5, "end": 7.2, "session_time": 7.5,
        "note": "they all jump me"}
    # a stream copy starts on the keyframe before the start mark (7.0 s here), so the file has 0.5 s of lead
    assert 6.1 <= length(clip) <= 6.35
    [kill] = meta["events"]
    assert (kill["kind"], kill["who"]) == ("kill", "Foe") and abs(kill["t"] - 3.0) <= 0.15

    assert desk.get("/api/state").json()["clips"] == [
        {**meta, "summary": {"places": [], "counts": [{"n": 1, "one": "kill", "many": "kills"}]}}]
    assert desk.get(f"/clip/{clip.name}").body == clip.read_bytes()
    again = desk.post("/api/export", {"name": NAME, "part": 1, "start": 1.5, "end": 7.2, "label": "Triple Kill!"})
    assert again.json()["file"] == "2026-11-20_triple-kill-2.mp4"
    assert not list((desk.root / NAME).glob(".export-*"))  # the joined pieces are cleaned up


@pytest.mark.parametrize(("start", "end", "expected"), [
    (1.5, 10.5, [{"kind": "big", "who": "Pyroblast", "amount": 4850, "t": pytest.approx(5.5, abs=0.15)}]),
    (10.5, 16.5, []),
])
def test_export_preserves_big_hits_from_the_source_part(desk, media, start, end, expected):
    use_media(media, desk.root, splits=(1,))
    log = CombatLog(desk.logs, T0 - 5)
    log.hit(T0 + 2, 9000, crit=True)
    log.hit(T0 + 12.5, 4850, spell="Pyroblast", crit=True)
    for i in range(20):
        log.hit(T0 + 17 + i / 4, 1000 + i, crit=True)
    log.write()
    moments = desk.get(f"/api/timeline?name={NAME}&part=1").json()["moments"]
    assert [(m["kind"], m["t"]) for m in moments] == [("big", 6.5)]

    meta = desk.post("/api/export", {"name": NAME, "part": 1, "start": start, "end": end}).json()
    clip = desk.inbox / meta["file"]
    assert length(clip) == pytest.approx(end - start + 0.5, abs=0.15)
    assert json.loads(clip.with_suffix(".json").read_text()) == meta
    assert meta["events"] == expected


def test_clip_events_keep_their_fields_and_order(desk, media):
    d = use_media(media, desk.root)
    (d / "tags").write_text(f"{T0 + 12:.3f}\n")
    CombatLog(desk.logs, T0 - 5).kill(T0 + 10, foe("Foe")).kill(T0 + 14, foe("Bar")).write()
    meta = desk.post("/api/export", {"name": NAME, "start": 8.0, "end": 16.0, "label": "pair"}).json()
    events = json.loads((desk.inbox / meta["file"]).with_suffix(".json").read_text())["events"]
    assert [list(e) for e in events] == [["kind", "who", "t"], ["t", "kind"], ["kind", "who", "t", "multi"]]
    assert [(e["kind"], e.get("who"), e.get("multi")) for e in events] == [
        ("kill", "Foe", None), ("tag", None, None), ("kill", "Bar", 2)]
    lead = length(desk.inbox / meta["file"]) - 8.0
    assert [round(e["t"] - lead, 1) for e in events] == [2.0, 4.0, 6.0]


def test_simultaneous_exports_keep_both_clips(desk, media):
    use_media(media, desk.root)
    desk.start()

    def save(end):
        response = desk.post("/api/export", {"name": NAME, "start": 0, "end": end, "label": "play"})
        assert response.status == 200
        return response.json()

    with ThreadPoolExecutor(2) as pool:
        clips = list(pool.map(save, (4, 8)))
    assert len({c["file"] for c in clips}) == 2
    for c in clips:
        video = desk.inbox / c["file"]
        assert length(video) == pytest.approx(c["end"], abs=0.15)
        assert json.loads(video.with_suffix(".json").read_text()) == c


def test_empty_export_leaves_no_clip(desk, media, fakes):
    use_media(media, desk.root)
    fakes("ffmpeg", '#!/bin/sh\nfor output do :; done\ntouch "$output"\n')
    response = desk.post("/api/export", {"name": NAME, "start": 0, "end": 4, "label": "play"})
    assert response.status == 500
    assert not list(desk.inbox.iterdir())


def test_export_preserves_orphan_metadata(desk, media):
    use_media(media, desk.root)
    desk.inbox.mkdir()
    existing = desk.inbox / "2026-11-20_play-1.json"
    existing.write_text("{}")
    response = desk.post("/api/export", {"name": NAME, "start": 0, "end": 4, "label": "play"})
    assert response.json()["file"] == "2026-11-20_play-2.mp4"
    assert existing.read_text() == "{}"


def test_a_pruned_sessions_clip_still_counts_its_kills(desk, media):
    use_media(media, desk.root)
    CombatLog(desk.logs, T0 - 5).kill(T0 + 10, foe("Foe")).write()
    meta = desk.post("/api/export", {"name": NAME, "start": 8.0, "end": 12.0, "label": "old"}).json()
    sidecar = (desk.inbox / meta["file"]).with_suffix(".json")
    sidecar.write_text(json.dumps({k: v for k, v in meta.items() if k != "game"}))  # cut before games were recorded
    shutil.rmtree(desk.root / NAME)
    [clip] = desk.get("/api/state").json()["clips"]
    assert clip["summary"] == {"places": [], "counts": [{"n": 1, "one": "kill", "many": "kills"}]}


def test_export_refuses_what_it_cannot_cut(desk, media):
    use_media(media, desk.root)
    short = desk.post("/api/export", {"name": NAME, "start": 2.0, "end": 2.3})
    assert short.status == 400 and short.json() == {"error": "the clip is shorter than half a second"}
    missing = desk.post("/api/export", {"name": "2026-01-01_00-00-00", "start": 0, "end": 5})
    assert missing.status == 404 and missing.json() == {"error": "no such session"}
    beyond = desk.post("/api/export", {"name": NAME, "start": 100.0, "end": 110.0})
    assert beyond.status == 500 and beyond.json() == {"error": "that part of the session isn't recorded yet"}
    assert desk.post("/api/export", {"name": NAME, "start": 0, "end": 5, "label": "???"}).json()["file"] \
        == "2026-11-20_clip-1.mp4"


def test_thumbnails_are_made_once_per_piece(desk, media):
    d = use_media(media, desk.root)
    r = desk.get(f"/t/{NAME}/2.jpg")
    assert r.status == 200 and r.body[:2] == b"\xff\xd8" and r.headers["Content-Type"] == "image/jpeg"
    assert (d / "thumbs" / "00002.jpg").read_bytes() == r.body
    assert desk.get(f"/t/{NAME}/99.jpg").status == 404


def test_old_single_file_session(desk, media):
    shutil.copy(media / "old.mp4", desk.root / OLD)
    make_session(desk.root)  # a newer session next to it
    old = desk.get("/api/state").json()["sessions"][1]
    assert (old["name"], old["kind"], old["live"]) == (OLD, "mp4", False)
    assert old["duration"] == pytest.approx(20.0, abs=0.1) and old["size"] == (desk.root / OLD).stat().st_size
    assert [p["part"] for p in old["parts"]] == [0]

    info = desk.get(f"/api/part?name={OLD}&part=0").json()
    assert info["url"] == f"/s/{OLD}" and info["starts"] == [0.0, 6.0, 12.0, 18.0]
    assert (info["first"], info["offset"], info["live"], info["t0"]) == (0, 0.0, False, OLD_START)
    ranged = desk.get(f"/s/{OLD}", Range="bytes=0-99")
    assert ranged.status == 206 and ranged.headers["Content-Type"] == "video/mp4" and len(ranged.body) == 100

    thumb = desk.get(f"/t/{OLD}/1.jpg")
    assert thumb.status == 200 and thumb.body[:2] == b"\xff\xd8"
    assert (desk.root / ".thumbs" / OLD / "00001.jpg").is_file()

    CombatLog(desk.logs, OLD_START - 5).kill(OLD_START + 8, foe("Foe")).write()
    assert desk.get(f"/api/timeline?name={OLD}&part=0").json()["moments"] == [
        {"t": 8.0, "kind": "kill", "text": "Killed Foe"}]
    meta = desk.post("/api/export", {"name": OLD, "start": 4.0, "end": 12.0, "label": "old one"}).json()
    assert meta["file"] == "2026-11-19_old-one-1.mp4" and meta["session_time"] == 4.0
    assert length(desk.inbox / meta["file"]) == pytest.approx(8.0, abs=0.15)
    assert [e["who"] for e in meta["events"]] == ["Foe"]


def test_retag_adds_moments_to_clips_exported_without_them(desk, media):
    use_media(media, desk.root, splits=(1,))
    meta = desk.post("/api/export", {"name": NAME, "part": 1, "start": 1.5, "end": 7.2, "label": "a"}).json()
    assert meta["events"] == []
    sidecar = desk.inbox / "2026-11-20_a-1.json"
    for drop in ({"events"}, {"events", "session_time"}):  # the oldest clips only have part and start
        sidecar.write_text(json.dumps({k: v for k, v in meta.items() if k not in drop}))
        CombatLog(desk.logs, T0 - 5).kill(T0 + 10, foe("Foe")).write()
        out = desk.run(RETAG)
        assert "2026-11-20_a-1.mp4: 1 events" in out
        [kill] = json.loads(sidecar.read_text())["events"]
        assert kill["who"] == "Foe" and abs(kill["t"] - 3.0) <= 0.15
    assert desk.run(RETAG) == ""  # nothing left to do


def test_retag_keeps_both_endpoints_and_counts_a_later_split_once(desk, media):
    session = use_media(media, desk.root)
    meta = desk.post("/api/export", {"name": NAME, "start": 4.2, "end": 8}).json()
    sidecar = (desk.inbox / meta["file"]).with_suffix(".json")
    del meta["events"]
    sidecar.write_text(json.dumps(meta))

    (session / "splits").write_text("1\n")
    (session / "tags").write_text(f"{T0 + 8:.3f}\n")
    log = CombatLog(desk.logs, T0 - 5)
    log.kill(T0 + 4.2, foe("First")).kill(T0 + 6, foe("Split")).kill(T0 + 8, foe("Last")).write()
    desk.run(RETAG)
    events = json.loads(sidecar.read_text())["events"]
    assert [e.get("who", e["kind"]) for e in events] == ["First", "Split", "Last", "tag"]
    lead = length(desk.inbox / meta["file"]) - 3.8
    assert [e["t"] - lead for e in events] == pytest.approx([0, 1.8, 3.8, 3.8], abs=0.05)


def test_gameplay_refresh_after_export_preserves_originals_and_edits(desk, media):
    session = use_media(media, desk.root, splits=(1,))
    meta = desk.post("/api/export", {"name": NAME, "part": 1, "start": 1, "end": 7}).json()
    clip = desk.inbox / meta["file"]
    legacy = clip.with_suffix(".json").read_bytes()
    path = clip.with_suffix(".pepite.json")
    assert not path.exists()

    log = CombatLog(desk.logs, T0).kill(T0 + 8, foe("Ash"))
    log.write()
    (session / "tags").write_text(f"{T0 + 9}\n")
    refresh = [*RETAG, "--gameplay"]
    assert "saved gameplay" in desk.run(refresh)
    doc = json.loads(path.read_text())
    assert doc["player"] == "Me"
    assert doc["game"] == "wow" and doc["version"] == "0.2"
    assert [e["type"] for e in doc["events"]] == ["killing_blow", "tag"]
    assert doc["events"][1]["t"] == pytest.approx(2 + meta["offset"])
    assert path.stat().st_mode & 0o077 == 0
    before = path.stat().st_mtime_ns
    assert desk.run(refresh) == ""
    assert path.stat().st_mtime_ns == before

    log.interrupt(T0 + 10, foe("Ash")).write()
    assert "saved gameplay" in desk.run(refresh)
    updated = json.loads(path.read_text())
    assert updated["events"][:2] == doc["events"]
    assert updated["events"][2]["type"] == "interrupt"
    updated["editor_note"] = "Hold this frame"
    path.write_text(json.dumps(updated))
    assert "edited" in desk.run(refresh)
    assert json.loads(path.read_text()) == updated
    assert clip.with_suffix(".json").read_bytes() == legacy
    assert len(desk.get("/api/state").json()["clips"]) == 1


def test_refresh_adds_late_wow_save_to_existing_combat_log_once(desk, media):
    use_media(media, desk.root)
    CombatLog(desk.logs, T0 - 10).zone(T0 - 3, 489, "Warsong Gulch").kill(T0 + 4, foe("Ash")).write()
    meta = desk.post("/api/export", {"name": NAME, "start": 1, "end": 8, "mode": "exact"}).json()
    path = (desk.inbox / meta["file"]).with_suffix(".pepite.json")
    [original] = json.loads(path.read_text())["events"]
    save = desk.wow / "WTF" / "Account" / "Demo" / "SavedVariables" / "Pepite.lua"
    save.parent.mkdir(parents=True)
    save.write_text(f"""PepiteEvents = {{
    "1|{int(T0)}|1|1|3400|Me|489|Warsong Gulch|tag|private",
    "1|{int(T0)}|1|2|6400|Me|489|Warsong Gulch|flag_capture|Me|Alliance",
    "1|{int(T0)}|1|3|12000|Me|489|Warsong Gulch|match|12000|win|2|1|3|100|0",
}}
""")
    refresh = [*RETAG, "--gameplay"]
    assert "saved gameplay" in desk.run(refresh)
    updated = path.read_text()
    assert "private" not in updated
    doc = json.loads(updated)
    assert doc["context"]["match"]["result"] == "win"
    tag, kill, capture = doc["events"]
    assert kill == original and kill["t"] == 3
    assert (tag["type"], tag["t"], capture["type"], capture["t"]) == ("tag", 2, "flag_capture", 5)
    assert desk.run(refresh) == "" and path.read_text() == updated


def test_refresh_keeps_the_more_complete_export_when_log_is_truncated(desk, media):
    use_media(media, desk.root)
    log = CombatLog(desk.logs, T0).kill(T0 + 2, foe("Ash"))
    log.kill(T0 + 4, foe("Ember")).write()
    meta = desk.post("/api/export", {"name": NAME, "start": 1, "end": 7}).json()
    path = (desk.inbox / meta["file"]).with_suffix(".pepite.json")
    saved = path.read_bytes()
    assert len(json.loads(saved)["events"]) == 2
    CombatLog(desk.logs, T0).kill(T0 + 2, foe("Ash")).write()
    assert "earlier evidence" in desk.run([*RETAG, "--gameplay"])
    assert path.read_bytes() == saved


def test_reserved_gameplay_name_and_bad_companion_do_not_block_other_clips(desk, media):
    use_media(media, desk.root)
    desk.inbox.mkdir()
    orphan = desk.inbox / "2026-11-20_win-1.pepite.json"
    orphan.write_text("handwritten")
    data = {"name": NAME, "start": 1, "end": 8, "label": "win"}
    first = desk.post("/api/export", data).json()
    second = desk.post("/api/export", data).json()
    assert first["file"] == "2026-11-20_win-2.mp4"
    assert orphan.read_text() == "handwritten"
    (desk.inbox / second["file"]).with_suffix(".pepite.json").symlink_to(orphan)
    CombatLog(desk.logs, T0).kill(T0 + 3, foe("Ash")).write()
    result = desk.run([*RETAG, "--gameplay"])
    assert "not a regular file" in result and "saved gameplay" in result
    assert orphan.read_text() == "handwritten"
    assert (desk.inbox / first["file"]).with_suffix(".pepite.json").is_file()


def test_write_leaves_existing_sidecar_whole_on_encode_error(tmp_path):
    from pepite import export

    clip = tmp_path / "2026-11-20_keep-1.mp4"
    sidecar = clip.with_suffix(".json")
    original = '{"file": "2026-11-20_keep-1.mp4"}\n'
    sidecar.write_text(original, encoding="utf-8")
    with pytest.raises(UnicodeEncodeError):
        export.write({"file": clip.name, "note": "\ud800"}, clip)
    assert sidecar.read_text(encoding="utf-8") == original
