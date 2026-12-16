"""Frame and audio cues in real clips, including packets outside the marks."""

import subprocess

import pytest

from conftest import START, needs_ffmpeg, session_name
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
    (1.02, 2, range(31, 60)), (1.00001, 2.001, range(31, 61)),
])
def test_exact_keeps_only_frames_inside_fractional_marks(source, tmp_path, start, end, frames):
    path, _ = source
    clip = tmp_path / "clip.mp4"
    ffmpeg.cut(path, start, end - start, clip, ffmpeg.Mode.EXACT)
    assert frame_numbers(clip) == list(frames)


def test_fast_measures_audio_lead_and_reordered_video_tail(source, tmp_path):
    path, audio = source
    span = ffmpeg.copy_span(path, 3, 2)
    assert span.start == pytest.approx(-1.08 if audio else -1)
    assert span.first_video == -1
    clip = tmp_path / "clip.mp4"
    ffmpeg.cut(path, 3, 2, clip, ffmpeg.Mode.FAST)
    frames = frame_numbers(clip)
    assert frames[0] == 60 and frames[-1] > 150
    assert span.end == pytest.approx((frames[-1] + 1) / 30 - 3)
