"""FFmpeg operations on local recordings and clips."""

import subprocess
import threading
from dataclasses import dataclass
from enum import Enum
from fractions import Fraction
from math import isfinite
from pathlib import Path

_QUIET = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y"]
MP4_INPUT = ["-protocol_whitelist", "file", "-f", "mov", "-enable_drefs", "0"]
_durations: dict[tuple[str, int], float | None] = {}


def duration(p: Path) -> float | None:
    key = (str(p), p.stat().st_size)
    if key not in _durations:
        r = subprocess.run(["ffprobe", "-v", "error", *MP4_INPUT, "-show_entries", "format=duration",
                            "-of", "csv=p=0", str(p)], capture_output=True, text=True)
        try:
            _durations[key] = float(r.stdout.strip())
        except ValueError:
            _durations[key] = None
    return _durations[key]


def still(source: list[str], out: Path) -> None:
    """Write the first frame of an input (ffmpeg input arguments) as a small jpeg."""
    tmp = out.with_suffix(".part.jpg")
    subprocess.run([*_QUIET, *source, "-frames:v", "1", "-vf", "scale=320:-2", "-q:v", "5", str(tmp)],
                   capture_output=True)
    if not tmp.exists():
        raise FileNotFoundError(out)
    tmp.replace(out)


class Mode(str, Enum):
    FAST = "fast"
    EXACT = "exact"


@dataclass(frozen=True)
class CopySpan:
    """Packet times relative to the in mark, before the MP4 muxer shifts them."""

    start: float
    end: float
    first_video: float


def _cut_args(src: Path, start: float, length: float, mode: Mode, origin: float = 0.0) -> list[str]:
    seek = start if mode == Mode.FAST else int(start)
    args = [*_QUIET, "-nostdin", "-xerror", "-ss", f"{seek + origin:.6f}", *MP4_INPUT, "-i", str(src),
            "-map", "0:v:0", "-map", "0:a:0?", "-map_metadata", "-1", "-map_metadata:s", "-1", "-map_chapters", "-1"]
    if mode == Mode.FAST:
        return [*args, "-t", f"{length:.6f}", "-c", "copy"]
    # A fractional input seek rounds to stream ticks and can admit the frame just before the mark.
    offset = start - seek
    trim = f"start={offset:.6f}:end={offset + length:.6f}"
    return [*args, "-vf", f"settb=AVTB,trim={trim},setpts=PTS-{offset:.6f}/TB",
            "-af", f"atrim={trim},asetpts=PTS-{offset:.6f}/TB", "-fps_mode", "passthrough", "-enc_time_base:v", "demux",
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-c:a", "aac"]


def copy_span(src: Path, start: float, length: float) -> CopySpan:
    args = _cut_args(src, start, length, Mode.FAST)
    first = video = float("inf")
    last = -first
    bases = {}
    error = "Cannot measure Fast copy timestamps. Try Exact cut."
    with subprocess.Popen([*args, "-f", "framecrc", "pipe:1"], stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, text=True) as proc:
        timer = threading.Timer(120, proc.kill)
        timer.start()
        try:
            for line in proc.stdout:
                if line.startswith("#tb "):
                    _, stream, base = line.split()
                    bases[int(stream.rstrip(":"))] = float(Fraction(base))
                elif not line.startswith("#"):
                    index, _, pts, ticks = map(int, line.split(",", 4)[:4])
                    if ticks <= 0 or pts == -(1 << 63):
                        raise ValueError
                    t = pts * bases[index]
                    first = min(first, t)
                    last = max(last, (pts + ticks) * bases[index])
                    if index == 0:
                        video = min(video, t)
            proc.wait()
        except (ValueError, KeyError, ZeroDivisionError) as e:
            proc.kill()
            raise RuntimeError(error) from e
        finally:
            timer.cancel()
    if proc.returncode or not isfinite(video):
        raise RuntimeError(error)
    return CopySpan(first, last, video)


def video_times(clip: Path) -> tuple[float, float]:
    """First video packet PTS and container start time, in seconds."""
    result = subprocess.run(["ffprobe", "-v", "error", *MP4_INPUT, "-select_streams", "v:0", "-read_intervals", "%+#1",
                             "-show_entries", "packet=pts_time:format=start_time", "-of", "csv=p=0", str(clip)],
                            capture_output=True, text=True, timeout=30)
    try:
        pts, start = map(float, result.stdout.splitlines())
        if result.returncode or not isfinite(pts) or not isfinite(start):
            raise ValueError
        return pts, start
    except ValueError:
        raise RuntimeError("Cannot read the first video timestamp.") from None


def cut(src: Path, start: float, length: float, dst: Path, mode: Mode = Mode.FAST, origin: float = 0.0) -> float:
    """Write the clip and return the time of the in mark in the output MP4."""
    args = _cut_args(src, start, length, mode, origin)
    if mode == Mode.FAST:
        args += ["-avoid_negative_ts", "make_zero"]
    try:
        r = subprocess.run([*args, "-abort_on", "empty_output_stream", "-movflags", "+faststart", str(dst)],
                           capture_output=True, text=True, timeout=max(120, 10 * length))
    except subprocess.TimeoutExpired as e:
        raise RuntimeError("The clip took too long to encode. Try a shorter selection.") from e
    if r.returncode != 0 or not dst.exists() or not dst.stat().st_size:
        raise RuntimeError(r.stderr.strip() or "ffmpeg failed")
    if mode == Mode.EXACT:
        return 0.0
    first, _ = video_times(dst)
    return first - copy_span(src, start + origin, length).first_video
