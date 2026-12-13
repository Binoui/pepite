import json
import subprocess
from dataclasses import dataclass
from decimal import Decimal
from pathlib import Path
from sys import float_info
from typing import TypedDict

from .export import Inbox
from .store import NotFound

FPS = 30
SAMPLE_RATE = 48000


class Cut(TypedDict):
    file: str
    start: float
    end: float


@dataclass(frozen=True)
class Source:
    path: Path
    duration: float
    audio: bool


def sequence(raw: object) -> list[Cut]:
    if not isinstance(raw, list) or not 1 <= len(raw) <= 50:
        raise ValueError("Choose between 1 and 50 cuts.")
    cuts = []
    for item in raw:
        if not isinstance(item, dict) or not isinstance(item.get("file"), str):
            raise ValueError("Invalid cut.")
        start, end = item.get("start"), item.get("end")
        if any(type(t) not in (int, float) or not 0 <= t <= float_info.max for t in (start, end)):
            raise ValueError("Use finite, nonnegative cut times.")
        if Decimal(str(end)) - Decimal(str(start)) < Decimal("0.1"):
            raise ValueError("Each cut must last at least 0.1 seconds.")
        cuts.append(Cut(file=item["file"], start=start, end=end))
    return cuts


def clip_names(cuts: list[Cut]) -> list[str]:
    return list(dict.fromkeys(cut["file"] for cut in cuts))


def _probe(path: Path) -> Source:
    result = subprocess.run(["ffprobe", "-v", "error", "-f", "mov", "-show_entries",
                             "format=duration:stream=codec_type", "-of", "json", str(path)],
                            capture_output=True, text=True)
    try:
        info = json.loads(result.stdout)
        streams = {s["codec_type"] for s in info["streams"]}
        duration = float(info["format"]["duration"])
        if result.returncode or "video" not in streams or not 0 < duration <= float_info.max:
            raise ValueError
    except (KeyError, ValueError):
        raise ValueError(f"Cannot read video in {path.name}.") from None
    return Source(path, duration, "audio" in streams)


def sources(inbox: Inbox, clips: list[str]) -> dict[str, Source]:
    if not isinstance(clips, list) or not 1 <= len(clips) <= 50:
        raise ValueError("Choose between 1 and 50 clips.")
    try:
        paths = {name: inbox.clip(name) for name in clips}
    except NotFound:
        raise ValueError("A source clip is missing or invalid.") from None
    return {name: _probe(path) for name, path in paths.items()}


def check_ranges(cuts: list[Cut], media: dict[str, Source]) -> None:
    for cut in cuts:
        if cut["end"] > media[cut["file"]].duration:
            raise ValueError(f"Cut exceeds the duration of {cut['file']}.")


def encode(cuts: list[Cut], media: dict[str, Source], output: Path) -> None:
    check_ranges(cuts, media)
    inputs, filters, pairs = [], [], []
    elapsed = 0.0
    frames = 0
    for i, cut in enumerate(cuts):
        source = media[cut["file"]]
        length = cut["end"] - cut["start"]
        elapsed += length
        end_frame = round(elapsed * FPS)
        count = end_frame - frames
        frames = end_frame
        samples = count * SAMPLE_RATE // FPS
        inputs.extend(["-ss", f"{cut['start']:.6f}", "-t", f"{length:.6f}", "-threads", "1",
                       "-f", "mov", "-i", str(source.path)])
        filters.append(
            f"[{i}:v:0]setpts=PTS-STARTPTS,fps={FPS},tpad=stop_mode=clone:stop={count},trim=end_frame={count},"
            "scale=w='2*trunc(min(1920,1080*dar)/2)':h='2*trunc(min(1080,1920/dar)/2)',"
            f"setsar=1,pad=1920:1080:(ow-iw)/2:(oh-ih)/2,format=yuv420p[v{i}]"
        )
        audio = (f"[{i}:a:0]aresample={SAMPLE_RATE}:async=1:first_pts=0,aformat=channel_layouts=stereo,apad"
                 if source.audio else f"anullsrc=r={SAMPLE_RATE}:cl=stereo")
        filters.append(f"{audio},atrim=end_sample={samples},asetpts=N/SR/TB[a{i}]")
        pairs.append(f"[v{i}][a{i}]")
    filters.append("".join(pairs) + f"concat=n={len(cuts)}:v=1:a=1[v][a]")
    result = subprocess.run(
        ["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-abort_on", "empty_output_stream", *inputs,
         "-filter_complex_threads", "2", "-filter_complex", ";".join(filters), "-map", "[v]", "-map", "[a]",
         "-c:v", "libx264", "-preset", "veryfast", "-crf", "18", "-c:a", "aac", "-b:a", "192k",
         "-movflags", "+faststart", str(output)], capture_output=True, text=True)
    if result.returncode or not output.is_file() or not output.stat().st_size:
        raise RuntimeError(result.stderr.strip() or "FFmpeg could not render the montage.")
