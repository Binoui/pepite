import hashlib
import json
import os
import stat
import subprocess
import tempfile
from dataclasses import dataclass
from math import isfinite
from pathlib import Path

from . import clip_format, ffmpeg
from .store import Session
from .timeline import Timelines

_MAX_BYTES = 2 * 1024 * 1024


@dataclass(frozen=True)
class Companion:
    path: Path
    digest: str
    clip: dict
    anchors: dict

    def summary(self, start: float = 0, end: float | None = None) -> list[str]:
        if end is None:
            end = self.clip["media"]["duration"]
        return clip_format.summary(self.clip, self.anchors, start, end)


def _label(value: str) -> bool:
    return isinstance(value, str) and 0 < len(value) <= 100 and value.isprintable() and bool(value.strip())


def _check_fields(doc: dict) -> None:
    context, sources = doc["context"], doc["sources"]
    if not sources or not _label(context.get("zone", doc["game"])):
        raise ValueError
    for name, player in context["players"].items():
        if not _label(name) or not isinstance(player, dict):
            raise ValueError
    for name, source in sources.items():
        if not _label(name) or not source["scope"].strip() or source["kind"] not in (
                "addon", "combat_log", "video", "player"):
            raise ValueError
    for key in ("events", "states", "plays", "links"):
        if not isinstance(doc.get(key, []), list):
            raise ValueError
    for item in context.get("items", []):
        if not _label(item["name"]) or type(item["spell_id"]) is not int:
            raise ValueError
    if "match" in context:
        match = context["match"]
        if match["source"] not in sources or "result" in match and match["result"] not in ("win", "loss", "draw"):
            raise ValueError
        if any(type(match.get(key, 0)) is not int for key in ("killing_blows", "deaths")):
            raise ValueError
    for row in doc["events"] + doc["states"]:
        if not _label(row["id"]) or not _label(row["type"]):
            raise ValueError
        if any(k in row and not _label(row[k]) for k in ("spell", "interrupted", "broken_by", "flag", "team")):
            raise ValueError
        if any(k in row and type(row[k]) is not int for k in ("before", "after", "spell_id", "target_hp")):
            raise ValueError
        if "amount" in row and (type(row["amount"]) not in (float, int) or not isfinite(row["amount"])):
            raise ValueError
        if row["type"] in ("flag_carry", "flag_capture") and not ("flag" in row and "actor" in row):
            raise ValueError
        if row["type"] == "score_change" and "team" not in row:
            raise ValueError
    if any(row["type"] == "flag_carry" for row in doc["events"]):
        raise ValueError
    for state in doc["states"]:
        if state["type"] in ("score_change", "duel_win", "killing_blow", "flag_capture"):
            raise ValueError
        if any(state.get(key, True) is not True for key in ("active_before_clip", "open_at_end")):
            raise ValueError


def for_edit(clip: Path) -> Companion | None:
    def opener(path, flags):
        return os.open(path, flags | os.O_NOFOLLOW | os.O_NONBLOCK)

    path = clip.with_suffix(".pepite.json")
    try:
        with open(path, "rb", opener=opener) as stream:
            info = os.fstat(stream.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_size > _MAX_BYTES:
                return None
            raw = stream.read(_MAX_BYTES + 1)
        if len(raw) > _MAX_BYTES:
            return None
        doc = json.loads(raw.decode("utf-8"))
        if (doc["format"], doc["version"], doc["game"], doc["media"]["file"]) != ("pepite", "0.2", "wow", clip.name):
            return None
        _check_fields(doc)
        anchors = clip_format.index(doc)
        return Companion(path, hashlib.sha256(raw).hexdigest(), doc, anchors)
    except (OSError, ValueError, KeyError, TypeError, AttributeError, OverflowError, RecursionError):
        return None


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
