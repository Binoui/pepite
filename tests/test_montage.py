import json
import shutil
import subprocess
from concurrent.futures import ThreadPoolExecutor
from threading import Event

import pytest

from conftest import needs_ffmpeg
from pepite import montage
from pepite.export import Inbox
from pepite.studio import ConflictError, Studio


def post(desk, endpoint, payload, expected=200):
    response = desk.request("/api/" + endpoint, payload, {"Content-Type": "application/json"})
    assert response.status == expected, response.body
    return response.json()


@pytest.fixture(scope="module")
def footage(tmp_path_factory):
    folder = tmp_path_factory.mktemp("montage")
    ffmpeg = ["ffmpeg", "-v", "error", "-f", "lavfi", "-i"]
    subprocess.run([*ffmpeg, "color=red:s=320x180:r=24:d=1[r];color=blue:s=320x180:r=24:d=1[b];"
                    "[r][b]concat=n=2:v=1:a=0", "-f", "lavfi", "-i", "sine=d=1.8",
                    "-c:v", "libx264", folder / "sound.mp4"], check=True)
    subprocess.run([*ffmpeg, "color=lime:s=120x160:r=50:d=1", "-c:v", "libx264",
                    folder / "silent.mp4"], check=True)
    return folder


@pytest.fixture
def cuts(desk, footage):
    desk.inbox.mkdir()
    for path in footage.glob("*.mp4"):
        shutil.copy(path, desk.inbox)
        (desk.inbox / path.with_suffix(".json").name).write_text(json.dumps({"file": path.name, "end": 0.1}))
    return [{"file": "sound.mp4", "start": 1.25, "end": 1.75},
            {"file": "silent.mp4", "start": 0.5, "end": 1},
            {"file": "sound.mp4", "start": 0, "end": 0.5}]


@needs_ffmpeg
def test_sources_and_montage_survive_web_saves_and_reopen(desk, cuts):
    clips = ["sound.mp4", "silent.mp4"]
    assert post(desk, "sources", {"clips": clips}) == {"durations": {"sound.mp4": 2, "silent.mp4": 1}}
    draft = post(desk, "montage", {"title": "My cuts", "sequence": cuts})
    assert draft["format"] == "montage" and draft["clips"] == clips and draft["rev"] == 1
    assert draft["sequence"] == cuts and draft["brief"] == ""
    web = dict(title="New title", format="montage", brief="Music", id=draft["id"], rev=1)
    post(desk, "project", dict(web, clips=clips[::-1]), 400)
    post(desk, "project", dict(web, clips=clips[:1]), 400)
    post(desk, "project", dict(web, clips=clips, format="short"), 400)
    prompt = post(desk, "prompt", {"id": draft["id"], "rev": 1})["prompt"]
    sources = [json.loads(line) for line in prompt.splitlines() if line.startswith("{")]
    assert [(s["path"], s["start"], s["end"]) for s in sources] == [
        (str(desk.inbox / c["file"]), c["start"], c["end"]) for c in cuts]
    edited = post(desk, "project", dict(web, clips=clips))
    assert edited["sequence"] == cuts and edited["rev"] == 2
    update = dict(title="Final", id=draft["id"], sequence=cuts[1:])
    post(desk, "montage", dict(update, rev=1), 409)
    saved = post(desk, "montage", dict(update, rev=2))
    assert saved["brief"] == "Music" and saved["clips"] == clips[::-1]
    assert saved["sequence"] == cuts[1:] and saved["rev"] == 3
    desk.stop()
    desk.start()
    assert desk.get("/api/state").json()["projects"] == [saved]


@needs_ffmpeg
def test_montage_brief_and_cuts_share_a_revision(desk, cuts):
    draft = post(desk, "montage", dict(title="Intro", sequence=cuts, brief="Open on the flag."))
    request = dict(id=draft["id"], rev=draft["rev"])
    assert "Open on the flag." in post(desk, "prompt", request)["prompt"]
    update = dict(request, title="Final", sequence=cuts[1:])
    post(desk, "montage", dict(update, brief="a" * 10001), 400)
    edited = post(desk, "montage", dict(update, brief=""))
    assert edited["brief"] == "" and edited["sequence"] == cuts[1:]
    post(desk, "montage", dict(update, brief="Stale"), 409)
    post(desk, "prompt", request, 400)


@needs_ffmpeg
def test_native_studio_supports_short_and_highlight_formats(desk, cuts):
    draft = post(desk, "montage", dict(title="Duel Short", format="short", sequence=cuts[:1], brief="Keep it tight."))
    assert draft["format"] == "short" and draft["sequence"] == cuts[:1]
    prepared = post(desk, "prompt", dict(id=draft["id"], rev=draft["rev"]))
    assert "vertical 9:16 Short" in prepared["prompt"]
    receipt = post(desk, "handoff", dict(id=draft["id"], rev=draft["rev"], version=prepared["version"],
                                         token=prepared["token"], action="copy"))
    assert receipt["action"] == "Copied"
    updated = post(desk, "montage", dict(id=draft["id"], rev=draft["rev"], title="Duel Highlight",
                                         format="highlight", sequence=cuts, brief="Show the opener."))
    assert updated["format"] == "highlight" and len(updated["history"]) == 1
    rendered = post(desk, "render", dict(id=updated["id"], rev=updated["rev"]))["file"]
    assert rendered.endswith(".mp4")


@needs_ffmpeg
def test_invalid_sources_and_ranges(desk, cuts):
    (desk.inbox / "linked.mp4").symlink_to(desk.inbox / "sound.mp4")
    (desk.inbox / "broken.mp4").write_bytes(b"bad")
    for clips in ([], "sound.mp4", [[]], ["sound.mp4"] * 51, ["../sound.mp4"], ["linked.mp4"], ["broken.mp4"]):
        post(desk, "sources", {"clips": clips}, 400)
    for sequence in ([], cuts * 17, [None], [dict(cuts[0], file="linked.mp4")]):
        post(desk, "montage", dict(title="Bad", sequence=sequence), 400)
    for start, end in ((-1, 1), (10**400, 1.0), (False, 1), (0, "1"), (1, 1), (1, 0), (0, 0.099), (0, 2.001),
                       (float("nan"), 1), (0, float("inf"))):
        post(desk, "montage", dict(title="Bad", sequence=[dict(cuts[0], start=start, end=end)]), 400)
    assert desk.get("/api/state").json()["projects"] == []
    post(desk, "montage", dict(title="Shortest", sequence=[dict(cuts[0], start=0.2, end=0.3)]))


def test_montage_endpoints_require_local_json(desk):
    for path in ("/api/sources", "/api/montage", "/api/render"):
        assert desk.post(path, {}).status == 415
        assert desk.request(path, {}, {"Origin": "null", "Content-Type": "application/json"}).status == 403


@needs_ffmpeg
def test_render_decodes_trimmed_order_and_audio_and_keeps_versions(desk, cuts):
    draft = post(desk, "montage", dict(title="Render", sequence=cuts))
    request = dict(id=draft["id"], rev=1)
    post(desk, "render", dict(request, rev=2), 409)
    renders = desk.inbox / "studio" / draft["id"] / "renders"
    assert not list(renders.iterdir())
    first = post(desk, "render", request)["file"]
    path = renders / first
    ffmpeg = ["ffmpeg", "-v", "error", "-i", path]
    video = subprocess.check_output([*ffmpeg, "-vf", "crop=2:2,scale=1:1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
    assert len(video) == 45 * 3
    for frame, color in [(7, [0, 0, 255]), (22, [0, 255, 0]), (37, [255, 0, 0])]:
        assert list(video[3 * frame:3 * frame + 3]) == pytest.approx(color, abs=8)
    audio = subprocess.check_output([*ffmpeg, "-ac", "1", "-ar", "8000", "-f", "s16le", "-"])
    samples = memoryview(audio).cast("h")
    assert len(samples) == pytest.approx(12000, abs=200)
    assert max(samples[500:3500]) > 500 and max(samples[8500:11500]) > 500
    assert max(map(abs, samples[4500:7500])) < 10
    original = path.read_bytes()
    second = post(desk, "render", request)["file"]
    assert second != first and path.read_bytes() == original
    assert desk.get(f"/render/{draft['id']}/{first}").body == original
    [project] = desk.get("/api/state").json()["projects"]
    assert set(project["versions"]) == {first, second} and project["rev"] == 1
    assert {p.name for p in renders.iterdir()} == {first, second}


@needs_ffmpeg
def test_legacy_montage_and_render_rechecks_sources_and_paths(desk, cuts, tmp_path):
    legacy = post(desk, "project", dict(title="Web", format="montage", brief="Intro", clips=["silent.mp4"]))
    assert "sequence" not in legacy
    request = dict(id=legacy["id"], rev=1)
    version = post(desk, "render", request)["file"]
    saved = post(desk, "montage", dict(request, title="Native", sequence=cuts))
    assert saved["versions"] == [version] and saved["brief"] == "Intro"
    request["rev"] = 2
    renders = desk.inbox / "studio" / saved["id"] / "renders"
    renders.rename(tmp_path / "versions")
    renders.symlink_to(tmp_path / "versions")
    post(desk, "render", request, 400)
    renders.unlink()
    (tmp_path / "versions").rename(renders)
    shutil.copy(desk.inbox / "silent.mp4", desk.inbox / "sound.mp4")
    post(desk, "render", request, 400)
    (desk.inbox / "sound.mp4").unlink()
    post(desk, "render", request, 400)
    assert list(renders.iterdir()) == [renders / version]
    assert desk.get("/api/state").json()["projects"] == [saved]


@needs_ffmpeg
def test_cuts_beyond_audio_track_keep_video_and_silence(desk, cuts):
    tail = dict(cuts[0], start=1.875, end=2)
    project = post(desk, "montage", dict(title="Silent tail", sequence=[tail] * 4))
    name = post(desk, "render", {"id": project["id"], "rev": 1})["file"]
    path = desk.inbox / "studio" / project["id"] / "renders" / name
    raw = subprocess.check_output(["ffprobe", "-v", "error", "-show_entries", "stream=codec_type,duration",
                                   "-of", "json", path])
    streams = {s["codec_type"]: float(s["duration"]) for s in json.loads(raw)["streams"]}
    assert streams == pytest.approx({"video": 0.5, "audio": 0.5}, abs=0.02)


@needs_ffmpeg
def test_save_during_render_prevents_stale_publication(desk, cuts, monkeypatch):
    studio = Studio(Inbox(desk.inbox))
    draft = studio.save_montage(dict(title="Draft", sequence=cuts))
    rendered, resume = Event(), Event()
    encode = montage.encode

    def pause_before_publish(*args):
        encode(*args)
        rendered.set()
        assert resume.wait(5)

    monkeypatch.setattr(montage, "encode", pause_before_publish)
    with ThreadPoolExecutor(1) as pool:
        result = pool.submit(studio.render_montage, draft["id"], 1)
        try:
            assert rendered.wait(10)
            edited = studio.save_montage(dict(draft, title="Edited", sequence=cuts[:1]))
            assert edited["versions"] == [] and edited["rev"] == 2
        finally:
            resume.set()
        with pytest.raises(ConflictError):
            result.result()
    assert not list((studio.root / draft["id"] / "renders").iterdir())
