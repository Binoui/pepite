"""Frame and audio cues in real clips, including packets outside the marks."""

import array
import json
import subprocess

import pytest

from conftest import RETAG, START, T0, CombatLog, foe, needs_ffmpeg, session_name, use_media
from pepite import ffmpeg

pytestmark = needs_ffmpeg
NAME = session_name(START)


def media_bytes(*args):
    return subprocess.check_output(["ffmpeg", "-v", "error", *args])


@pytest.fixture(params=[False, True], ids=["silent", "audio"])
def source(desk, request):
    path = desk.root / f"{NAME}.mp4"
    audio = ["-f", "lavfi", "-i", "sine=frequency=600:sample_rate=48000:d=6",
             "-af", "volume=0:enable='lt(t,2.5)'", "-c:a", "aac"] if request.param else []
    media_bytes("-f", "lavfi", "-i", "color=black:s=128x72:r=30:d=6", *audio,
                "-vf", "geq=lum='16+N':cb='128':cr='128'", "-c:v", "libx264", "-g", "60",
                "-sc_threshold", "0", "-metadata", "title=private", "-metadata:s:v", "handler_name=private", path)
    return path, request.param


def frame_numbers(path):
    pixels = media_bytes("-i", path, "-vf", "crop=2:2,extractplanes=y", "-fps_mode", "passthrough",
                         "-f", "rawvideo", "-")
    return [pixel - 16 for pixel in pixels[::4]]


@pytest.mark.parametrize(("start", "end", "frames"), [
    (1.02, 2, range(31, 60)), (1.00001, 2.001, range(31, 61)), (2.116, 3.911, range(64, 118)),
])
def test_exact_keeps_only_frames_inside_fractional_marks(source, tmp_path, start, end, frames):
    path, _ = source
    clip = tmp_path / "clip.mp4"
    ffmpeg.cut(path, start, end - start, clip, ffmpeg.Mode.EXACT)
    assert frame_numbers(clip) == list(frames)


def preview(desk, data, **headers):
    return desk.request("/api/export-preview", data, {"Content-Type": "application/json", **headers})


def test_preview_shows_all_copied_packets_without_publishing(desk, source):
    path, audio = source
    data = {"name": path.name, "part": 0, "start": 3, "end": 5, "mode": "fast"}
    result = preview(desk, data)
    assert result.status == 200, result.body
    assert preview(desk, {**data, "start": 1, "end": 6}).json() == {"start": 0, "end": 6}
    assert not desk.inbox.exists()
    meta = desk.post("/api/export", data).json()
    clip = desk.inbox / meta["file"]
    frames = frame_numbers(clip)
    assert frames[0] == 60 and frames[-1] > 150
    assert result.json() == pytest.approx({"start": 1.92 if audio else 2, "end": (frames[-1] + 1) / 30})


@pytest.mark.parametrize("mode", ["fast", "exact"])
def test_wow_events_follow_the_saved_video_and_sound_through_retag(desk, source, mode):
    path, audio = source
    log = CombatLog(desk.logs, START - 5)
    log.kill(START + 0.5, foe("Before")).kill(START + 2.5, foe("Foe")).kill(START + 5.05, foe("After")).write()
    result = desk.post("/api/export", {"name": path.name, "start": 1, "end": 5, "mode": mode, "note": "local note"})
    assert result.status == 200, result.body
    meta = result.json()
    clip = desk.inbox / meta["file"]
    sidecar = clip.with_suffix(".json")
    assert json.loads(sidecar.read_text()) == meta
    assert (meta["mode"], meta["start"], meta["end"]) == (mode, 1, 5)
    payload = clip.read_bytes()
    assert payload.index(b"moov") < payload.index(b"mdat")
    assert all(text not in payload for text in (b"private", b"local note", b"Foe"))
    info = json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-show_streams", "-of", "json", clip]))
    video, *sound = info["streams"]
    assert (video["codec_name"], video["width"], video["height"], video["avg_frame_rate"]) == ("h264", 128, 72, "30/1")
    assert [s["codec_name"] for s in sound] == (["aac"] if audio else [])
    frames = frame_numbers(clip)
    if mode == "exact":
        assert frames == list(range(30, 150))
    else:
        assert frames[0] == 0 and frames[-1] > 150
    cue = float(video["start_time"]) + frames.index(75) / 30
    assert meta["offset"] == pytest.approx(cue - 1.5, abs=0.001)
    [kill] = meta.pop("events")
    assert kill["who"] == "Foe" and kill["t"] == pytest.approx(cue, abs=0.005)
    gameplay = json.loads(clip.with_suffix(".pepite.json").read_text())
    assert gameplay["media"]["file"] == clip.name
    assert gameplay["media"]["duration"] == pytest.approx(float(video["start_time"]) + len(frames) / 30, abs=0.001)
    assert gameplay["origin"]["start"] == pytest.approx(meta["session_time"] - meta["offset"])
    blows = [e for e in gameplay["events"] if e["type"] == "killing_blow"]
    assert len(blows) == (3 if mode == "fast" else 1)
    assert any(e["t"] == pytest.approx(cue, abs=0.005) for e in blows)
    assert all(0 <= e["t"] < gameplay["media"]["duration"] for e in blows)
    if audio:
        samples = array.array("h", media_bytes("-i", clip, "-vn", "-ar", "48000", "-ac", "1", "-f", "s16le", "-"))
        tone = next(i for i, sample in enumerate(samples) if abs(sample) > 200)
        assert float(sound[0]["start_time"]) + tone / 48000 == pytest.approx(cue, abs=0.025)
    sidecar.write_text(json.dumps(meta))
    desk.run(RETAG)
    assert json.loads(sidecar.read_text())["events"] == [kill]


def test_both_modes_use_part_seconds_for_split_hls(desk, media):
    folder = use_media(media, desk.root, splits=(1,))
    CombatLog(desk.logs, T0 - 5).kill(T0 + 10, foe("Foe")).write()
    data = {"name": NAME, "part": 1, "start": 1.5, "end": 7.2, "mode": "fast"}
    bounds = preview(desk, data).json()
    assert 0.97 < bounds["start"] <= 1 and 7.2 <= bounds["end"] < 7.23
    for mode in ("exact", "fast"):
        meta = desk.post("/api/export", {**data, "mode": mode}).json()
        assert (meta["mode"], meta["part"], meta["session_time"]) == (mode, 1, 7.5)
        [kill] = meta["events"]
        assert kill["t"] == pytest.approx(2.5 if mode == "exact" else 3.0, abs=0.025)
        if mode == "exact":
            assert len(frame_numbers(desk.inbox / meta["file"])) == 171
    assert not list(folder.glob(".export-*"))


def test_legacy_retag_estimates_the_lead_when_mode_and_offset_are_missing(desk, media):
    use_media(media, desk.root)
    meta = desk.post("/api/export", {"name": NAME, "start": 1.5, "end": 5}).json()
    assert meta["mode"] == "fast"
    sidecar = (desk.inbox / meta["file"]).with_suffix(".json")
    sidecar.write_text(json.dumps({k: v for k, v in meta.items() if k not in ("mode", "offset", "events")}))
    assert desk.get("/api/state").json()["clips"][0]["mode"] == "fast"
    CombatLog(desk.logs, T0 - 5).kill(T0 + 3, foe("Foe")).write()
    desk.run(RETAG)
    [kill] = json.loads(sidecar.read_text())["events"]
    assert kill["t"] == pytest.approx(2, abs=0.05)


def test_refuse_invalid_requests_before_cutting(desk, media):
    use_media(media, desk.root, splits=(1,))
    data = {"name": NAME, "part": 0, "start": 1, "end": 5, "mode": "fast"}
    assert preview(desk, data, Origin="null").status == 403
    assert desk.post("/api/export-preview", data).status == 415
    assert preview(desk, {**data, "mode": "exact"}).status == 400
    for invalid in ({"mode": None}, {"mode": []}, {"mode": "copy"}, {"start": -1}, {"start": True},
                    {"end": float("inf")}, {"start": float("nan")}, {"start": None}, {"end": 7},
                    {"end": 1.2}, {"part": 0.5}, {"name": []}, {"end": 10**400}):
        body = {**data, **invalid}
        for result in (preview(desk, body), desk.post("/api/export", body)):
            assert result.status == 400 and result.json()["error"], (invalid, result.body)
    assert desk.post("/api/export", {**data, "note": "\ud800"}).status == 400
    assert not desk.inbox.exists()


def test_failed_encoder_or_probe_never_publishes_a_clip(desk, media, fakes):
    use_media(media, desk.root)
    fakes("ffmpeg", '''#!/bin/sh
echo "$@" >> "$CALLS/ffmpeg"
echo "encoder unavailable" >&2
exit 1
''')
    data = {"name": NAME, "start": 1, "end": 5}
    error = desk.post("/api/export", {**data, "mode": "exact"})
    assert error.status == 500 and "encoder unavailable" in error.json()["error"]
    assert len((fakes.calls / "ffmpeg").read_text().splitlines()) == 1
    error = preview(desk, {**data, "mode": "fast"})
    assert error.status == 500 and "Exact cut" in error.json()["error"]
    assert not list(desk.inbox.iterdir())


def test_missing_packet_duration_fails_preview(desk, media, fakes):
    use_media(media, desk.root)
    fakes("ffmpeg", "#!/bin/sh\necho '#tb 0: 1/30'\necho '0, 0, 0, 0, 20, 0x12345678'\n")
    result = preview(desk, {"name": NAME, "start": 1, "end": 5, "mode": "fast"})
    assert result.status == 500 and "Exact cut" in result.json()["error"]
    assert not desk.inbox.exists()


def test_split_hls_uses_the_first_video_frame_even_when_audio_starts_earlier(desk, source, tmp_path):
    path, _ = source
    hls = tmp_path / "hls"
    hls.mkdir()
    media_bytes("-i", path, "-c", "copy", "-f", "hls", "-hls_time", "2", "-hls_list_size", "0",
                "-hls_segment_type", "fmp4", "-hls_segment_filename", hls / "seg%05d.m4s", hls / "index.m3u8")
    use_media(tmp_path, desk.root, splits=(1,))
    CombatLog(desk.logs, T0 - 5).kill(T0 + 3, foe("Foe")).write()
    data = {"name": NAME, "part": 1, "start": 0.5, "end": 1.5}
    for mode in ("exact", "fast"):
        meta = desk.post("/api/export", {**data, "mode": mode}).json()
        clip = desk.inbox / meta["file"]
        frames = frame_numbers(clip)
        if mode == "exact":
            assert frames == list(range(75, 105))
        else:
            bounds = preview(desk, {**data, "mode": mode}).json()
            assert bounds == pytest.approx({"start": 0, "end": (frames[-1] + 1) / 30 - 2})
        [kill] = meta["events"]
        assert kill["t"] == pytest.approx(0.5 if mode == "exact" else 1 + 2 / 30, abs=0.01)
