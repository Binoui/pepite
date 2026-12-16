"""Managed copies of recordings, outside the recorder's rotation."""

import errno
import json
import re
import shutil
import subprocess
import tempfile
import threading
import uuid
from collections.abc import Iterable
from datetime import datetime
from math import isfinite
from pathlib import Path

from . import ffmpeg
from .store import FILE_STEP, NAME, FileSession, NotFound, Store

IMPORT = re.compile(rf"(?a:{NAME}_[0-9a-f]{{32}}\.mp4)")
MKV_INPUT = ["-protocol_whitelist", "file", "-f", "matroska"]


def _check_recording(source: Path, options: list[str]) -> None:
    result = subprocess.run([
        "ffprobe", "-v", "error", *options, "-show_entries",
        "format=duration:stream=codec_type,codec_name,width,height:stream_disposition=attached_pic",
        "-of", "json", str(source),
    ], capture_output=True)
    if result.returncode:
        raise ValueError("Cannot read this recording. Choose a valid MP4 or MKV file.")
    info = json.loads(result.stdout)
    duration = float(info["format"].get("duration", 0))
    if not isfinite(duration) or duration <= 0:
        raise ValueError("The recording has no usable duration.")
    streams = info["streams"]
    tracks = sorted((s.get("codec_type", ""), s.get("codec_name", "")) for s in streams)
    video = ("video", "h264")
    if tracks not in ([video], [("audio", "aac"), video]):
        raise ValueError("Choose one H.264 video track with at most one AAC audio track and no other tracks.")
    picture = next(s for s in streams if s["codec_type"] == "video")
    if picture["disposition"]["attached_pic"] or not picture.get("width") or not picture.get("height"):
        raise ValueError("Cannot read the video track.")


class ImportedRecording(FileSession):
    game = "imported"
    start = 0.0
    thumb_slots = threading.Semaphore(3)

    def __init__(self, folder: Path, label: str):
        super().__init__(Store(folder), folder.name + ".mp4")
        self.path = folder / "video.mp4"
        self.label = label

    def delete(self) -> None:
        shutil.rmtree(self.path.parent)

    def thumb(self, n: int) -> Path:
        out = self.store.root / f"{n:05d}.jpg"
        if out.is_symlink():
            raise NotFound("no such thumbnail")
        if not out.is_file():
            with self.thumb_slots, tempfile.TemporaryDirectory(dir=self.store.root) as tmp:
                still = Path(tmp) / "still.jpg"
                ffmpeg.still(["-ss", f"{n * FILE_STEP:.3f}", *ffmpeg.MP4_INPUT, "-i", str(self.path)], still)
                still.replace(out)
        return out


class Imports:
    def __init__(self, root: Path):
        self.root = root

    def add(self, label: str, size: int, chunks: Iterable[bytes]) -> ImportedRecording:
        if any(c in "/\\" or ord(c) < 32 for c in label) or not label.lower().endswith((".mp4", ".mkv")):
            raise ValueError("Choose an MP4 or MKV filename.")
        if self.root.is_symlink():
            raise ValueError("The imports folder cannot be a symbolic link.")
        self.root.mkdir(parents=True, exist_ok=True)
        remux = label.lower().endswith(".mkv")
        required = 2 * size if remux else size
        if required > shutil.disk_usage(self.root).free:
            raise OSError(errno.ENOSPC, "Not enough space for the recording")
        with tempfile.TemporaryDirectory(dir=self.root, prefix=".upload-") as tmp:
            staging = Path(tmp)
            video = staging / "video.mp4"
            source = staging / "source.mkv" if remux else video
            with source.open("wb") as file:
                file.writelines(chunks)
            if remux:
                _check_recording(source, MKV_INPUT)
                result = subprocess.run([
                    "ffmpeg", "-v", "error", "-nostdin", "-xerror", *MKV_INPUT, "-i", str(source),
                    "-map", "0", "-c", "copy", "-movflags", "+faststart", str(video),
                ], stderr=subprocess.DEVNULL)
                if result.returncode:
                    raise ValueError("Cannot remux this MKV recording to MP4.")
                source.unlink()
            _check_recording(video, ffmpeg.MP4_INPUT)
            (staging / "metadata.json").write_text(json.dumps({"label": label}), encoding="utf-8")
            folder = self.root / f"{datetime.now():%Y-%m-%d_%H-%M-%S}_{uuid.uuid4().hex}"
            staging.rename(folder)
        return ImportedRecording(folder, label)

    def get(self, name: str) -> ImportedRecording:
        if not isinstance(name, str) or not IMPORT.fullmatch(name) or self.root.is_symlink():
            raise NotFound("no such import")
        folder = self.root / name.removesuffix(".mp4")
        video, meta = folder / "video.mp4", folder / "metadata.json"
        if folder.is_symlink() or video.is_symlink() or meta.is_symlink() or not video.is_file() or not meta.is_file():
            raise NotFound("no such import")
        try:
            label = json.loads(meta.read_text(encoding="utf-8"))["label"]
        except (OSError, ValueError, KeyError, TypeError) as e:
            raise NotFound("no such import") from e
        if not isinstance(label, str):
            raise NotFound("no such import")
        return ImportedRecording(folder, label)

    def sessions(self) -> list[ImportedRecording]:
        out = []
        if self.root.is_dir() and not self.root.is_symlink():
            for folder in self.root.iterdir():
                try:
                    out.append(self.get(folder.name + ".mp4"))
                except NotFound:
                    pass
        return out

    def remove(self, name: str) -> None:
        self.get(name).delete()
