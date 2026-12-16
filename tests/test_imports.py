import http.client
import json
import re
import socket
import subprocess
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import quote

import pytest

from conftest import make_session, needs_ffmpeg
from pepite.imports import Imports
from pepite.store import NotFound, Store


def packets(path, stream):
    result = subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", stream, "-show_data_hash", "sha256",
        "-show_entries", "packet=data_hash", "-of", "json", str(path),
    ])
    return [packet["data_hash"] for packet in json.loads(result)["packets"]]


@needs_ffmpeg
def test_remux_preserves_video_and_audio_packets(tmp_path, media):
    original = tmp_path / "arena.MKV"
    subprocess.run(["ffmpeg", "-v", "error", "-i", str(media / "old.mp4"), "-c", "copy", str(original)], check=True)
    imports = Imports(tmp_path / ".imports")
    recording = imports.add(original.name, original.stat().st_size, [original.read_bytes()])
    assert recording.path.suffix == ".mp4"
    for stream in ("v", "a"):
        expected = packets(original, stream)
        assert expected and packets(recording.path, stream) == expected
    assert not list(imports.root.rglob("*.mkv"))


@needs_ffmpeg
def test_silent_video_and_failed_remux(tmp_path, media, fakes):
    silent = tmp_path / "silent.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-i", str(media / "old.mp4"), "-an", "-c", "copy", str(silent)],
                   check=True)
    imports = Imports(tmp_path / ".imports")
    recording = imports.add(silent.name, silent.stat().st_size, [silent.read_bytes()])
    assert packets(recording.path, "v") == packets(silent, "v")
    fakes("ffmpeg", "#!/bin/sh\nexit 1\n")
    with pytest.raises(ValueError, match="remux"):
        imports.add(silent.name, silent.stat().st_size, [silent.read_bytes()])
    assert list(imports.root.iterdir()) == [recording.path.parent]


@needs_ffmpeg
@pytest.mark.parametrize("tracks", [
    ["-c:v", "mpeg4"], ["-c:a", "mp3"], ["-map", "0", "-map", "0:a"], ["-map", "0", "-map", "0:v"], ["-vn"],
])
def test_unsupported_tracks_leave_no_copy(tmp_path, media, tracks):
    original = tmp_path / "unsupported.mkv"
    subprocess.run(["ffmpeg", "-v", "error", "-i", str(media / "old.mp4"), "-t", "1", "-c", "copy",
                    *tracks, str(original)], check=True)
    imports = Imports(tmp_path / ".imports")
    with pytest.raises(ValueError, match="H.264"):
        imports.add(original.name, original.stat().st_size, [original.read_bytes()])
    assert not list(imports.root.iterdir())


def test_interrupted_upload_is_never_visible(tmp_path):
    imports = Imports(tmp_path / ".imports")

    def chunks():
        yield b"partial file"
        assert not imports.sessions()
        raise OSError("disconnected")

    with pytest.raises(OSError):
        imports.add("raid.mp4", 100, chunks())
    assert not list(imports.root.iterdir())


@needs_ffmpeg
def test_imports_refuse_symlinks(tmp_path, media):
    imports = Imports(tmp_path / ".imports")
    original = media / "old.mp4"
    recording = imports.add(original.name, original.stat().st_size, [original.read_bytes()])
    folder = recording.path.parent
    for target in [recording.path, folder / "metadata.json", folder, imports.root]:
        saved = target.rename(tmp_path / "outside")
        target.symlink_to(saved)
        assert not imports.sessions()
        with pytest.raises(NotFound):
            imports.remove(recording.name)
        assert saved.exists()
        target.unlink()
        saved.rename(target)
    (folder / "00000.jpg").symlink_to(original)
    with pytest.raises(NotFound):
        imports.get(recording.name).thumb(0)


def upload(desk, data, label="raid.mp4", *, lengths=None, **headers):
    conn = http.client.HTTPConnection("127.0.0.1", desk.port, timeout=15)
    try:
        conn.putrequest("POST", "/api/import", skip_host="Host" in headers)
        values = {"Content-Type": "application/octet-stream", "X-Pepite-Filename": quote(label, safe=""), **headers}
        for key, value in values.items():
            conn.putheader(key, value)
        for size in [len(data)] if lengths is None else lengths:
            conn.putheader("Content-Length", size)
        conn.endheaders(data)
        conn.sock.shutdown(socket.SHUT_WR)
        response = conn.getresponse()
        return response.status, json.loads(response.read())
    finally:
        conn.close()


def remove(desk, name, **headers):
    return desk.request("/api/remove-import", {"name": name}, {"Content-Type": "application/json", **headers})


def test_import_and_removal_require_local_requests(desk):
    desk.start()
    for headers in [{"Host": "example.com"}, {"Origin": "null"}, {"Origin": "http://example.com"},
                    {"Sec-Fetch-Site": "cross-site"}]:
        assert upload(desk, b"x", **headers)[0] == 403
        assert remove(desk, "x", **headers).status == 403
    assert upload(desk, b"{}", **{"Content-Type": "application/json"})[0] == 415
    assert remove(desk, "x", **{"Content-Type": "text/plain"}).status == 415
    assert remove(desk, "a" * 65536).status == 413
    assert not desk.inbox.exists()


def test_import_checks_free_space_before_reading_upload(desk):
    desk.start()
    status, result = upload(desk, b"", lengths=[2**60])
    assert status == 507 and "space" in result["error"]
    assert not list((desk.inbox / ".imports").glob("*"))


def test_import_requires_one_filename_and_exact_length(desk):
    desk.start()
    for lengths in ([], [0], [-1], [1, 1], ["1, 1"], ["+1"], [8]):
        status, result = upload(desk, b"x", lengths=lengths)
        assert status == 400 and result["error"]
    assert upload(desk, b"x", **{"Transfer-Encoding": "chunked"})[0] == 400
    for encoded in ("", "bad%FF.mp4", "bad%.mp4", "..%2Fraid.mp4", "raid.mov"):
        assert upload(desk, b"x", **{"X-Pepite-Filename": encoded})[0] == 400
    assert not list((desk.inbox / ".imports").glob("*"))


@needs_ffmpeg
def test_corrupt_or_mislabeled_media_leaves_no_copy(desk, media):
    desk.start()
    assert upload(desk, b"not a video")[0] == 400
    assert upload(desk, (media / "old.mp4").read_bytes(), "renamed.mkv")[0] == 400
    assert not list((desk.inbox / ".imports").iterdir())


@needs_ffmpeg
def test_same_name_imports_survive_rotation_restart_and_removal(desk, media, tmp_path):
    session = make_session(desk.root)
    baseline = desk.get("/api/state").json()
    original = tmp_path / 'Défi <boss> #1 & 50% + "🐉".MP4'
    data = (media / "old.mp4").read_bytes()
    original.write_bytes(data)
    headers = {"Origin": f"http://127.0.0.1:{desk.port}", "Sec-Fetch-Site": "same-origin"}

    def send(_):
        status, result = upload(desk, original.read_bytes(), original.name, **headers)
        assert status == 200, result
        return result["name"]

    with ThreadPoolExecutor(2) as pool:
        name, other = pool.map(send, range(2))
    assert name != other
    state = desk.get("/api/state").json()
    assert state["disk"] == baseline["disk"]
    assert baseline["sessions"][0] in state["sessions"]
    rows = [s for s in state["sessions"] if s["name"] in (name, other)]
    assert [s["name"] for s in rows] == sorted([name, other], reverse=True)
    for row in rows:
        assert re.fullmatch(r"[0-9]{4}-\d\d-\d\d_\d\d-\d\d-\d\d_[0-9a-f]{32}\.mp4", row["name"])
        assert row["label"] == original.name and row["kind"] == "mp4"
        assert row["game"] == {"id": "imported", "title": "Imported"}
        assert not row["kept"] and not row["live"] and "room" not in row
        assert row["size"] == len(data) and [p["part"] for p in row["parts"]] == [0]

    for bad in (session.name, "../" + name, name.upper(), name + "\n", name[:-5] + ".mp4"):
        assert remove(desk, bad).status == 404
    assert desk.post("/api/keep", {"name": name, "start": 2, "end": 6}).status == 404
    assert desk.post("/api/unkeep", {"name": name}).status == 404
    assert Store(desk.root).prune(0) == [session.name]
    moved = original.rename(tmp_path / "moved.mp4")
    desk.stop()
    desk.start()
    part = desk.get(f"/api/part?name={name}&part=0").json()
    assert part["t0"] == 0 and part["url"] == f"/s/{name}" and part["duration"] == pytest.approx(20, abs=0.1)
    assert desk.get(f"/api/timeline?name={name}").json() == {
        "game": "imported", "lanes": [], "moments": [], "tags": []}
    seek = desk.get(part["url"], Range="bytes=10-49")
    assert seek.status == 206 and seek.body == data[10:50]
    assert desk.get(f"/s/{name}/part0.m3u8").status == 404
    assert desk.get(f"/t/{name}/1.jpg").body.startswith(b"\xff\xd8")
    assert not (desk.root / ".thumbs").exists()
    clip = desk.post("/api/export", {"name": name, "start": 2, "end": 6, "label": "kill"}).json()
    assert clip["session"] == name and clip["game"] == "imported" and clip["events"] == []
    assert remove(desk, name).json() == {"name": name}
    assert desk.get(part["url"]).status == desk.get(f"/t/{name}/1.jpg").status == 404
    assert not (desk.inbox / ".imports" / name[:-4]).exists()
    assert desk.get(f"/s/{other}").body == moved.read_bytes() == data
    assert packets(desk.inbox / clip["file"], "v")
    assert [s["name"] for s in desk.get("/api/state").json()["sessions"]] == [other]
