"""The three things asked of ffmpeg: how long a file is, one frame of it, and a cut without re-encoding."""

import subprocess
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


def cut(src: Path, start: float, length: float, dst: Path) -> None:
    """Stream-copy `length` seconds of src from `start`. The copy begins on the keyframe before `start`."""
    r = subprocess.run([*_QUIET, "-ss", f"{start:.3f}", *MP4_INPUT, "-i", str(src), "-t", f"{length:.3f}", "-map", "0",
                        "-c", "copy", "-avoid_negative_ts", "make_zero", "-movflags", "+faststart", str(dst)],
                       capture_output=True, text=True)
    if r.returncode != 0 or not dst.exists() or not dst.stat().st_size:
        raise RuntimeError(r.stderr.strip() or "ffmpeg failed")
