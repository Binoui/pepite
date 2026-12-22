import hashlib
import json
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

from conftest import T0, CombatLog, foe, friend, needs_ffmpeg, upload
from pepite import ffmpeg
from pepite.config import Config
from pepite.desk import Desk
from pepite.games.wow.sync import Snapshot
from pepite.games.wow.timeline import CombatLogs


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


def attach(desk, name, data, revision="none", **headers):
    return upload(desk, "log-attach/" + name, data, **{
        "X-Pepite-Sha256": hashlib.sha256(data).hexdigest(), "X-Pepite-Index": "0",
        "X-Pepite-Time": "4.25", "X-Pepite-Revision": revision, **headers,
    })


def edit(desk, name, revision, **change):
    endpoint = "/api/log-adjust" if change else "/api/log-detach"
    return desk.request(endpoint, {"name": name, "revision": revision, **change}, {"Content-Type": "application/json"})


def import_video(desk, media):
    data = (media / "old.mp4").read_bytes()
    return upload(desk, "import", data, **{"X-Pepite-Filename": "arena.mp4"}).json()["name"]


@pytest.fixture
def recording(desk, media):
    desk.start()
    return import_video(desk, media)


@pytest.fixture
def source(tmp_path):
    log = CombatLog(tmp_path, T0).seen(T0 + 1, friend("Private"))
    log.hit(T0 + 51, -1).hit(T0 + 52, 420).taken(T0 + 54, 80)
    log.kill(T0 + 50, foe("Ash")).kill(T0 + 56, foe("Ember")).interrupt(T0 + 63, foe("Gale"))
    return log.write()


@needs_ffmpeg
def test_pair_adjust_restart_export_and_disconnect(desk, recording, source):
    name = recording
    CombatLog(desk.logs, T0).kill(T0 + 52, foe("Unrelated")).write()
    data = source.read_bytes().rstrip()
    folder = desk.inbox / ".imports" / name[:-4]
    preview = upload(desk, "log-preview/" + name, data).json()
    assert preview["sha256"] == hashlib.sha256(data).hexdigest()
    assert preview["anchors"] == [
        {"index": 0, "clock": "2026-11-20 20:00:50.400", "text": "Killed Ash"},
        {"index": 1, "clock": "2026-11-20 20:00:56.400", "text": "Killed Ember"},
        {"index": 2, "clock": "2026-11-20 20:01:03.400", "text": "Interrupted Gale's Holy Light"},
    ]
    assert {p.name for p in folder.iterdir()} == {"metadata.json", "video.mp4"}
    part_url, timeline_url = "/api/part?name=" + name, "/api/timeline?name=" + name
    before = desk.get(part_url).json()
    assert before["imported"] and before["sync"] is None and before["t0"] == 0
    sync = attach(desk, name, data).json()["sync"]
    assert sync["video_t"] == 4.25 and sync["anchor"] == "2026-11-20 20:00:50.400 · Killed Ash"
    saved = folder / "sync.json"
    assert saved.stat().st_mode & 0o077 == 0
    assert all(s not in saved.read_text() for s in ("Player-", "Private", "PARTY_KILL", str(source)))
    source.unlink()
    desk.stop()
    desk.start()
    [row] = desk.get("/api/state").json()["sessions"]
    assert row["imported"] and row["label"] == "arena.mp4" and row["game"]["id"] == "wow"
    assert row["sync"] == sync and desk.get(part_url).json() == {**before, "sync": sync}
    assert row["parts"][0]["summary"]["counts"][0]["n"] == 2
    timeline = desk.get(timeline_url).json()
    assert timeline["game"] == "wow"
    action = next(lane for lane in timeline["lanes"] if lane["id"] == "action")
    assert action["up"][5] == 420 and action["down"][7] == 80
    assert [(m["t"], m["text"]) for m in timeline["moments"]] == [
        (4.25, "Killed Ash"), (10.25, "Double kill: Ember"), (17.25, "Interrupted Gale's Holy Light")]
    adjusted = edit(desk, name, sync["revision"], video_t=15).json()["sync"]
    assert adjusted["revision"] != sync["revision"]
    assert desk.get("/api/state").json()["sessions"][0]["parts"][0]["summary"]["counts"][0]["n"] == 1
    assert desk.get(timeline_url).json()["moments"] == [{"t": 15, "text": "Killed Ash", "kind": "kill"}]
    meta = desk.post("/api/export", {"name": name, "start": 13.4, "end": 18}).json()
    clip = desk.inbox / meta["file"]
    assert meta == json.loads(clip.with_suffix(".json").read_text())
    assert meta["game"] == "wow" and meta["events"] == [
        {"kind": "kill", "who": "Ash", "t": pytest.approx(2, abs=0.1)}]
    companion = clip.with_suffix(".pepite.json").read_text()
    assert all(text not in companion for text in ("Unrelated", "Private", "Player-"))
    [kill] = [e for e in json.loads(companion)["events"] if e["type"] == "killing_blow"]
    assert kill["t"] == pytest.approx(2, abs=0.1)
    assert ffmpeg.duration(clip) == pytest.approx(5, abs=0.1)
    for _ in range(2):
        assert edit(desk, name, adjusted["revision"]).json() == {"sync": None}
    assert not saved.exists() and desk.get(part_url).json() == before
    assert desk.get(timeline_url).json() == {"game": "imported", "moments": [], "lanes": [], "tags": []}


@needs_ffmpeg
def test_rejected_uploads_and_stale_edits_preserve_the_link(desk, recording, source):
    name, data = recording, source.read_bytes()
    preview = "log-preview/" + name
    for endpoint in (preview, "log-attach/" + name):
        assert upload(desk, endpoint, data, Origin="null").status == 403
        assert upload(desk, endpoint, data, **{"Content-Type": "text/plain"}).status == 415
        assert upload(desk, endpoint, b"", **{"Content-Length": str((64 << 20) + 1)}).status == 413
    assert upload(desk, "log-preview/2026-02-01_12-00-00.mp4", data).status == 404
    assert upload(desk, preview, data, **{"Content-Length": str(len(data) + 1)}).status == 400
    for bad in (b"", b"not a log", b"a" * 65537, data.splitlines()[0]):
        result = upload(desk, preview, bad)
        assert result.status == 400 and result.json()["error"]
    sync = attach(desk, name, data).json()["sync"]
    revision = sync["revision"]
    assert upload(desk, preview, data).status == 200
    digest = hashlib.sha256(data).hexdigest()
    assert attach(desk, name, data + b"\n", revision, **{"X-Pepite-Sha256": digest}).status == 400
    for key, value in (("Index", -1), ("Index", 3), ("Time", "nan"), ("Time", "inf"), ("Time", 21)):
        assert attach(desk, name, data, revision, **{"X-Pepite-" + key: str(value)}).status == 400
    for video_t in (-1, 21, True, None, "1", float("nan"), float("inf")):
        assert edit(desk, name, revision, video_t=video_t).status == 400
    headers = {"Content-Type": "application/json", "Origin": "null"}
    for endpoint in ("log-adjust", "log-detach"):
        assert desk.request("/api/" + endpoint, {}, headers).status == 403
    assert desk.get("/api/part?name=" + name).json()["sync"] == sync
    with ThreadPoolExecutor(2) as pool:
        results = list(pool.map(lambda t: edit(desk, name, revision, video_t=t), [1, 2]))
    assert sorted(r.status for r in results) == [200, 409]
    winner = next(r.json()["sync"] for r in results if r.status == 200)
    assert attach(desk, name, data, revision).status == edit(desk, name, revision).status == 409
    assert desk.get("/api/part?name=" + name).json()["sync"] == winner


@needs_ffmpeg
def test_damaged_sync_still_allows_manual_cuts_and_repair(desk, recording, source, media):
    name, data = recording, source.read_bytes()
    other = import_video(desk, media)
    assert attach(desk, name, data).status == 200
    assert desk.get("/api/part?name=" + other).json()["sync"] is None
    saved = desk.inbox / ".imports" / name[:-4] / "sync.json"
    valid = json.loads(saved.read_text())
    valid["snapshot"]["moments"][-1].pop("spell")
    for damaged in ("{", json.dumps(valid), '{"version": 999}'):
        saved.write_text(damaged)
        part = desk.get("/api/part?name=" + name).json()
        assert part["sync"] is None and part["sync_error"]
        assert desk.get("/api/timeline?name=" + name).json()["game"] == "imported"
    clip = desk.post("/api/export", {"name": name, "start": 2, "end": 6}).json()
    assert clip["game"] == "imported" and clip["events"] == []
    assert attach(desk, name, data, **{"X-Pepite-Index": "1"}).status == 200
    assert desk.get("/api/timeline?name=" + name).json()["moments"][0]["text"] == "Double kill: Ember"
    saved.unlink()
    saved.symlink_to(source)
    assert desk.get("/api/part?name=" + name).json()["sync_error"]
    assert attach(desk, name, data).status == edit(desk, name, "none").status == 400
    assert source.read_bytes() == data


@needs_ffmpeg
def test_failed_publication_keeps_original_pair_without_scanning_wow(desk, recording, source, monkeypatch):
    def disk_full(*args):
        raise OSError("no space")

    monkeypatch.setattr(CombatLogs, "folder", lambda self: pytest.fail("Scanned the WoW install"))
    app = Desk(Config.from_env(desk.env()))
    assert not app.timeline(recording, 0)["moments"]
    sync = attach(desk, recording, source.read_bytes()).json()["sync"]
    replacement = Snapshot.parse(source.read_bytes().splitlines()).match(1, 8, 20)
    monkeypatch.setattr(Path, "replace", disk_full)
    with pytest.raises(OSError):
        app.imports.save_sync(recording, replacement, sync["revision"])
    assert app.part(recording, 0)["sync"] == sync
    assert app.timeline(recording, 0)["moments"][0]["t"] == 4.25
