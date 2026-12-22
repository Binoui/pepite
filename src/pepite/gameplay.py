"""Publish a clip's optional gameplay companion without changing its inbox metadata."""

import hashlib
import json
import os
import stat
import subprocess
import tempfile
from math import isfinite
from pathlib import Path

from . import ffmpeg
from .store import Session
from .timeline import Timelines


def _media(clip: Path) -> dict:
    probe = subprocess.run([
        "ffprobe", "-v", "error", *ffmpeg.MP4_INPUT, "-select_streams", "v:0", "-show_entries",
        "format=start_time,duration:stream=width,height,r_frame_rate,nb_frames", "-of", "json", str(clip),
    ], check=True, capture_output=True, timeout=30)
    info = json.loads(probe.stdout)
    container = info["format"]
    duration = round(float(container.get("start_time", 0)) + float(container["duration"]), 6)
    if not isfinite(duration) or duration <= 0:
        raise ValueError("Invalid clip duration")
    [stream] = info["streams"]
    media = {"file": clip.name, "duration": duration, "width": stream["width"], "height": stream["height"]}
    if stream.get("r_frame_rate", "0/0") != "0/0":
        media["fps"] = stream["r_frame_rate"]
    if stream.get("nb_frames", "").isdigit():
        media["frames"] = int(stream["nb_frames"])
    return media


def _encode(data: dict) -> bytes:
    def compact(value) -> str:
        return json.dumps(value, ensure_ascii=False, allow_nan=False)

    fields = []
    for key, value in data.items():
        if key in ("events", "states") and isinstance(value, list) and value:
            rows = ",\n    ".join(map(compact, value))
            encoded = f"[\n    {rows}\n  ]"
        else:
            encoded = compact(value)
        fields.append(f"  {compact(key)}: {encoded}")
    return ("{\n" + ",\n".join(fields) + "\n}\n").encode()


def _previous(path: Path) -> dict | None:
    try:
        mode = path.lstat().st_mode
    except FileNotFoundError:
        return None
    if not stat.S_ISREG(mode):
        raise ValueError("The companion is not a regular file")
    data = json.loads(path.read_bytes())
    if not isinstance(data, dict):
        raise ValueError("Unrecognized companion")
    digest = data.pop("generated_sha256", None)
    if data.get("version") != "0.2" or digest != hashlib.sha256(_encode(data)).hexdigest():
        raise ValueError("Keeping an edited or unrecognized companion")
    return data


def publish(clip: Path, session: Session, timelines: Timelines, start: float) -> bool:
    """Write a complete projection, or keep the last good copy if evidence went away."""
    path = clip.with_suffix(".pepite.json")
    previous = _previous(path)
    media = _media(clip)
    origin = {"session": session.name, "start": round(start, 6)}
    data = timelines.gameplay(session, origin["start"], media["duration"])
    if not data:
        return False
    doc = {"format": "pepite", "version": "0.2", "game": session.game,
           "media": media, "origin": origin, **data}
    if previous:
        if previous == doc:
            return False
        if any(previous[key] != doc[key] for key in ("origin", "media", "player")):
            raise ValueError("The recording or player changed")
        if "match" in previous["context"] and "match" not in doc["context"]:
            raise ValueError("Keeping the companion with earlier match data")
        for key in ("events", "states"):
            if not {e["id"] for e in previous[key]} <= {e["id"] for e in doc[key]}:
                raise ValueError("Keeping the companion with earlier evidence")

    doc["generated_sha256"] = hashlib.sha256(_encode(doc)).hexdigest()
    with tempfile.TemporaryDirectory(dir=path.parent, prefix=".gameplay-") as tmp:
        staged = Path(tmp) / path.name
        staged.write_bytes(_encode(doc))
        staged.chmod(0o600)
        if previous is None:
            os.link(staged, path)
        elif _previous(path) == previous:
            staged.replace(path)
        else:
            raise ValueError("The companion changed during refresh")
    return True
