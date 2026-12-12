import http.client
import json
import os
import re
import shutil
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

from conftest import needs_ffmpeg
from pepite.config import Config
from pepite.desk import Desk as CoreDesk
from pepite.store import NotFound


def raw_post(port: int, path: str, body: bytes, headers: dict[str, str]) -> tuple[int, dict[str, str], bytes]:
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        conn.putrequest("POST", path, skip_host="Host" in headers)
        for k, v in headers.items():
            conn.putheader(k, v)
        conn.putheader("Content-Length", str(len(body)))
        conn.endheaders(body)
        resp = conn.getresponse()
        return resp.status, dict(resp.getheaders()), resp.read()
    finally:
        conn.close()


def post_project(desk, payload):
    response = desk.request("/api/project", payload, {"Content-Type": "application/json"})
    return response.status, response.json()


def seed_clip(inbox: Path, name: str, data: bytes = b"fake-mp4-bytes") -> Path:
    inbox.mkdir(parents=True, exist_ok=True)
    clip = inbox / name
    clip.write_bytes(data)
    clip.with_suffix(".json").write_text(json.dumps({"file": name, "note": ""}) + "\n", encoding="utf-8")
    return clip


def test_project_create_update_order_and_desk_storage(desk):
    assert desk.get("/api/state").json()["projects"] == []
    seed_clip(desk.inbox, "2026-11-20_a-1.mp4")
    seed_clip(desk.inbox, "2026-11-20_b-1.mp4")

    status, first = post_project(desk, {
        "title": "Arena opener",
        "clips": ["2026-11-20_a-1.mp4", "2026-11-20_b-1.mp4"],
        "brief": "tight cuts on kills",
        "format": "short",
    })
    assert status == 200
    assert re.match(r"^[0-9a-f]{32}$", first["id"])
    assert first["rev"] == 1
    assert first["clips"] == ["2026-11-20_a-1.mp4", "2026-11-20_b-1.mp4"]
    assert first["versions"] == []
    assert first["updated"].endswith("Z")

    proj_dir = desk.inbox / "studio" / first["id"]
    manifest = json.loads((proj_dir / "project.json").read_text(encoding="utf-8"))
    assert "versions" not in manifest
    assert (proj_dir / "renders").is_dir()

    status, second = post_project(desk, {
        "title": "Montage",
        "clips": ["2026-11-20_b-1.mp4"],
        "brief": "best plays",
        "format": "montage",
    })
    assert status == 200

    state = desk.get("/api/state").json()
    assert [p["id"] for p in state["projects"]] == [second["id"], first["id"]]
    assert {c["file"] for c in state["clips"]} == {"2026-11-20_a-1.mp4", "2026-11-20_b-1.mp4"}

    status, updated = post_project(desk, {
        "id": first["id"],
        "rev": 1,
        "title": "Arena opener v2",
        "clips": ["2026-11-20_b-1.mp4", "2026-11-20_a-1.mp4"],
        "brief": "faster pacing",
        "format": "highlight",
    })
    assert status == 200
    assert updated["rev"] == 2
    assert updated["clips"] == ["2026-11-20_b-1.mp4", "2026-11-20_a-1.mp4"]
    assert [p["id"] for p in desk.get("/api/state").json()["projects"]] == [first["id"], second["id"]]

    core = CoreDesk(Config.from_env(desk.env()))
    assert core.studio.get(first["id"]) == updated
    with pytest.raises(NotFound):
        core.studio.get("0" * 32)


def test_stale_revision_and_concurrent_updates_return_409(desk):
    seed_clip(desk.inbox, "2026-11-20_a-1.mp4")
    _, proj = post_project(desk, {"title": "Draft", "clips": ["2026-11-20_a-1.mp4"], "brief": "", "format": "short"})

    def attempt(i: int) -> int:
        status, _ = post_project(desk, {
            "id": proj["id"], "rev": 1, "title": f"Race {i}",
            "clips": ["2026-11-20_a-1.mp4"], "brief": "", "format": "short",
        })
        return status

    with ThreadPoolExecutor(max_workers=6) as pool:
        statuses = list(pool.map(attempt, range(6)))

    assert statuses.count(200) == 1
    assert statuses.count(409) == 5

    stale, err = post_project(desk, {
        "id": proj["id"], "rev": 1, "title": "Stale",
        "clips": ["2026-11-20_a-1.mp4"], "brief": "", "format": "short",
    })
    assert stale == 409 and "error" in err


def test_project_validation_and_retaining_missing_existing_clips(desk, tmp_path):
    clip_a = seed_clip(desk.inbox, "2026-11-20_a-1.mp4")
    seed_clip(desk.inbox, "2026-11-20_b-1.mp4")
    outside = tmp_path / "outside.mp4"
    outside.write_bytes(b"outside")
    (desk.inbox / "2026-11-20_link-1.mp4").symlink_to(outside)

    bad_payloads = [
        {"title": 123, "clips": [], "brief": "", "format": "short"},
        {"title": "x" * 201, "clips": [], "brief": "", "format": "short"},
        {"title": "ok", "clips": [], "brief": "x" * 10001, "format": "short"},
        {"title": "ok", "clips": [], "brief": "", "format": "reel"},
        {"title": "ok", "clips": "2026-11-20_a-1.mp4", "brief": "", "format": "short"},
        {"title": "ok", "clips": ["../outside.mp4"], "brief": "", "format": "short"},
        {"title": "ok", "clips": [".hidden.mp4"], "brief": "", "format": "short"},
        {"title": "ok", "clips": ["2026-11-20_a-1.mp4", "2026-11-20_a-1.mp4"], "brief": "", "format": "short"},
        {"title": "ok", "clips": ["2026-11-20_missing-1.mp4"], "brief": "", "format": "short"},
        {"title": "ok", "clips": ["2026-11-20_link-1.mp4"], "brief": "", "format": "short"},
        {"rev": 1, "title": "ok", "clips": [], "brief": "", "format": "short"},
        {"id": "A" * 32, "rev": 1, "title": "ok", "clips": [], "brief": "", "format": "short"},
        {"id": "a" * 32, "rev": True, "title": "ok", "clips": [], "brief": "", "format": "short"},
        {"id": "a" * 32, "title": "ok", "clips": [], "brief": "", "format": "short"},
        {"title": "ok", "clips": [f"c{i}.mp4" for i in range(51)], "brief": "", "format": "short"},
    ]
    for bad in bad_payloads:
        status, _ = post_project(desk, bad)
        assert status == 400, bad

    missing_id_status, _ = post_project(desk, {
        "id": "b" * 32, "rev": 1, "title": "ok", "clips": [clip_a.name], "brief": "", "format": "short",
    })
    assert missing_id_status == 404

    _, proj = post_project(desk, {
        "title": "Keep missing", "clips": ["2026-11-20_a-1.mp4", "2026-11-20_b-1.mp4"],
        "brief": "", "format": "short",
    })
    clip_a.unlink()

    status, kept = post_project(desk, {
        "id": proj["id"], "rev": 1, "title": "Reordered",
        "clips": ["2026-11-20_b-1.mp4", "2026-11-20_a-1.mp4"],
        "brief": "", "format": "short",
    })
    assert status == 200 and kept["clips"] == ["2026-11-20_b-1.mp4", "2026-11-20_a-1.mp4"]

    unknown_new, _ = post_project(desk, {
        "id": proj["id"], "rev": 2, "title": "Add unknown",
        "clips": ["2026-11-20_a-1.mp4", "2026-11-20_nope-1.mp4"],
        "brief": "", "format": "short",
    })
    assert unknown_new == 400

    status, dropped = post_project(desk, {
        "id": proj["id"], "rev": 2, "title": "Drop missing",
        "clips": ["2026-11-20_b-1.mp4"],
        "brief": "", "format": "short",
    })
    assert status == 200 and dropped["rev"] == 3

    readd_missing, _ = post_project(desk, {
        "id": proj["id"], "rev": 3, "title": "Readd missing",
        "clips": ["2026-11-20_b-1.mp4", "2026-11-20_a-1.mp4"],
        "brief": "", "format": "short",
    })
    assert readd_missing == 400


def test_corrupt_manifests_are_ignored(desk, tmp_path):
    seed_clip(desk.inbox, "2026-11-20_a-1.mp4")
    _, valid = post_project(desk, {"title": "Good", "clips": ["2026-11-20_a-1.mp4"], "brief": "", "format": "short"})
    studio = desk.inbox / "studio"

    bad_json = studio / ("1" * 32)
    bad_json.mkdir()
    (bad_json / "project.json").write_text("{broken", encoding="utf-8")
    (bad_json / "renders").mkdir()
    (bad_json / "renders" / "v1.mp4").write_bytes(b"render")

    wrong_id = studio / ("2" * 32)
    wrong_id.mkdir()
    (wrong_id / "project.json").write_text(json.dumps({**valid, "id": "3" * 32}), encoding="utf-8")

    linked_proj = tmp_path / "external_proj"
    linked_proj.mkdir()
    (linked_proj / "project.json").write_text(json.dumps({**valid, "id": "4" * 32}), encoding="utf-8")
    (studio / ("4" * 32)).symlink_to(linked_proj)

    (studio / "not-a-hex-id").mkdir()

    assert [p["id"] for p in desk.get("/api/state").json()["projects"]] == [valid["id"]]
    assert desk.get(f"/render/{'1' * 32}/v1.mp4").status == 404


def test_renders_versions_range_and_symlink_blocking(desk, tmp_path):
    seed_clip(desk.inbox, "2026-11-20_a-1.mp4")
    _, proj = post_project(desk, {"title": "Edit", "clips": ["2026-11-20_a-1.mp4"], "brief": "", "format": "short"})
    proj_dir = desk.inbox / "studio" / proj["id"]
    renders = proj_dir / "renders"

    manifest = json.loads((proj_dir / "project.json").read_text(encoding="utf-8"))
    manifest["versions"] = ["spoofed.mp4"]
    (proj_dir / "project.json").write_text(json.dumps(manifest), encoding="utf-8")

    v1 = renders / "v1.mp4"
    v2 = renders / "v2.mp4"
    v1.write_bytes(b"A" * 200)
    v2.write_bytes(b"B" * 300)
    os.utime(v1, (1_700_000_000, 1_700_000_000))
    os.utime(v2, (1_700_000_100, 1_700_000_100))
    (renders / "notes.txt").write_text("ignore me", encoding="utf-8")
    (renders / ".hidden.mp4").write_bytes(b"hidden")
    (renders / "subdir.mp4").mkdir()
    outside = tmp_path / "secret.mp4"
    outside.write_bytes(b"secret")
    (renders / "link.mp4").symlink_to(outside)

    [listed] = desk.get("/api/state").json()["projects"]
    assert listed["versions"] == ["v2.mp4", "v1.mp4"]

    full = desk.get(f"/render/{proj['id']}/v2.mp4")
    assert full.status == 200 and full.headers["Content-Type"] == "video/mp4" and full.body == b"B" * 300

    partial = desk.get(f"/render/{proj['id']}/v2.mp4", Range="bytes=10-59")
    assert partial.status == 206
    assert partial.headers["Content-Range"] == "bytes 10-59/300"
    assert partial.body == b"B" * 50

    for bad_path in (
        f"/render/{proj['id']}/link.mp4",
        f"/render/{proj['id']}/.hidden.mp4",
        f"/render/{proj['id']}/subdir.mp4",
        f"/render/{proj['id']}/notes.txt",
        f"/render/{proj['id']}/spoofed.mp4",
        f"/render/{proj['id']}/../project.json",
    ):
        assert desk.get(bad_path).status == 404, bad_path


def test_same_origin_and_json_guard_on_new_post_only(desk):
    seed_clip(desk.inbox, "2026-11-20_a-1.mp4")
    desk.start()
    payload = {"title": "Guard", "clips": ["2026-11-20_a-1.mp4"], "brief": "", "format": "short"}
    body = json.dumps(payload).encode()

    def submit(*, data=body, **headers):
        values = {"Content-Type": "application/json", **headers}
        return raw_post(desk.port, "/api/project", data, values)[0]

    for host in (f"127.0.0.1:{desk.port}", f"localhost:{desk.port}"):
        assert submit(Host=host, Origin=f"http://{host}", **{"Sec-Fetch-Site": "same-origin"}) == 200
    assert submit(Host=f"evil.example:{desk.port}") == 403
    assert submit(Host="127.0.0.1:9999") == 403
    assert submit(Origin="http://evil.example") == 403
    assert submit(Origin="null") == 403
    assert submit(**{"Sec-Fetch-Site": "cross-site"}) == 403
    assert submit(**{"Content-Type": "text/plain"}) == 415
    assert submit(data=b"{not-json") == 400
    assert submit(data=b"[]") == 400

    legacy = desk.post("/api/unkeep", {"name": "2026-01-01_00-00-00"})
    assert legacy.status == 404


def test_inbox_clip_and_listing_reject_symlinks_and_traversal(desk, tmp_path):
    seed_clip(desk.inbox, "2026-11-20_real-1.mp4", b"real")
    outside = tmp_path / "secret.mp4"
    outside.write_bytes(b"secret")

    (desk.inbox / "2026-11-20_link-1.mp4").symlink_to(outside)
    (desk.inbox / "2026-11-20_link-1.json").write_text(
        json.dumps({"file": "2026-11-20_link-1.mp4"}) + "\n", encoding="utf-8"
    )
    (desk.inbox / "2026-11-20_escape-1.json").write_text(
        json.dumps({"file": "../secret.mp4"}) + "\n", encoding="utf-8"
    )
    outside_json = tmp_path / "outside.json"
    outside_json.write_text(json.dumps({"file": "2026-11-20_real-1.mp4"}) + "\n", encoding="utf-8")
    (desk.inbox / "2026-11-20_linkmeta-1.json").symlink_to(outside_json)
    (desk.inbox / ".hidden.mp4").write_bytes(b"hidden")

    clips = desk.get("/api/state").json()["clips"]
    assert [c["file"] for c in clips] == ["2026-11-20_real-1.mp4"]
    assert desk.get("/clip/2026-11-20_real-1.mp4").status == 200
    assert desk.get("/clip/2026-11-20_link-1.mp4").status == 404
    assert desk.get("/clip/.hidden.mp4").status == 404


@needs_ffmpeg
def test_poster_generates_lazily_caches_away_from_listings_and_rejects_symlinks(desk, media, tmp_path):
    desk.inbox.mkdir(parents=True, exist_ok=True)
    clip = desk.inbox / "2026-11-20_clip-1.mp4"
    shutil.copy(media / "old.mp4", clip)
    clip.with_suffix(".json").write_text(json.dumps({"file": clip.name}) + "\n", encoding="utf-8")

    (desk.inbox / "2026-11-20_link-1.mp4").symlink_to(media / "old.mp4")

    r1 = desk.get(f"/poster/{clip.name}.jpg")
    assert r1.status == 200
    assert r1.headers["Content-Type"] == "image/jpeg"
    assert r1.headers["Cache-Control"] == "max-age=86400"
    assert r1.body[:2] == b"\xff\xd8"

    cached = desk.inbox / ".posters" / f"{clip.name}.jpg"
    assert cached.is_file() and cached.read_bytes() == r1.body
    mtime_ns = cached.stat().st_mtime_ns

    r2 = desk.get(f"/poster/{clip.name}.jpg")
    assert r2.status == 200 and r2.body == r1.body
    assert cached.stat().st_mtime_ns == mtime_ns

    assert [c["file"] for c in desk.get("/api/state").json()["clips"]] == [clip.name]
    assert not list(desk.root.rglob("*.jpg"))

    assert desk.get("/poster/2026-11-20_missing-1.mp4.jpg").status == 404
    assert desk.get("/poster/2026-11-20_link-1.mp4.jpg").status == 404
