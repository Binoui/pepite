"""A temporary WoW library for one desktop window. Exported clips stay in the sample inbox."""

import os
import shutil
import subprocess
import tempfile
import threading
from dataclasses import replace
from datetime import datetime, timedelta
from pathlib import Path

from . import ffmpeg
from .config import Config
from .desk import Desk
from .server import make_server

START = datetime(2025, 6, 14, 20)
DURATION = 18
KILLS = ((8, "Ember", 440), (10, "Frost", 660))


def sample_config(cfg: Config, root: Path) -> Config:
    for tool in ("ffmpeg", "ffprobe"):
        if not shutil.which(tool):
            raise RuntimeError(f"Install {tool} to open the desktop sample.")

    sample = replace(cfg, sessions=root / "sessions", wow=root / "wow", inbox=cfg.inbox / "sample",
                     port=0, t3_project="")
    sample.sessions.mkdir()
    video = sample.sessions / f"{START:%Y-%m-%d_%H-%M-%S}.mp4"
    hue = "+".join(f"90*gte(t,{at})" for at, _, _ in KILLS)
    tones = "+".join(f"0.14*sin(2*PI*{hz}*t)*exp(-4*abs(t-{at}))" for at, _, hz in KILLS)
    result = subprocess.run([
        "ffmpeg", "-v", "error", "-nostdin",
        "-f", "lavfi", "-i", f"mandelbrot=s=480x270:r=24:maxiter=64:end_scale=0.01,hue=h='{hue}'",
        "-f", "lavfi", "-i", f"aevalsrc={tones}", "-t", str(DURATION),
        "-c:v", "libx264", "-preset", "ultrafast", "-g", "24", "-pix_fmt", "yuv420p",
        "-c:a", "aac", "-movflags", "+faststart", str(video),
    ], capture_output=True, text=True)
    if result.returncode or not video.is_file():
        reason = result.stderr.strip() or "Check libx264 and AAC support."
        raise RuntimeError(f"ffmpeg could not create the sample. {reason}")
    if not ffmpeg.duration(video):
        raise RuntimeError("ffprobe could not read the sample recording.")

    logs = sample.wow / "Logs"
    logs.mkdir(parents=True)
    log = logs / f"WoWCombatLog-{START:%m%d%y_%H%M%S}.txt"
    lines = [f'{START:%m/%d/%Y %H:%M:%S}.0000  ZONE_CHANGE,489,"Warsong Gulch",0\n']
    for at, name, _ in KILLS:
        stamp = START + timedelta(seconds=at)
        lines.append(f'{stamp:%m/%d/%Y %H:%M:%S}.0000  PARTY_KILL,Player-1-00000001,"Nova",0x511,0x0,'
                     f'Player-2-{at:08X},"{name}",0x548,0x0,0\n')
    end = START + timedelta(seconds=DURATION)
    lines.append(f'{end:%m/%d/%Y %H:%M:%S}.0000  ZONE_CHANGE,0,"UNKNOWN AREA",0\n')
    log.write_text("".join(lines))
    return sample


def run_sample(cfg: Config, binary: str) -> int:
    with tempfile.TemporaryDirectory(prefix="pepite-sample-") as root:
        sample = sample_config(cfg, Path(root))
        with make_server(Desk(sample)) as server:
            thread = threading.Thread(target=server.serve_forever)
            thread.start()
            try:
                env = {**os.environ, "PEPITE_PORT": str(server.server_port)}
                return subprocess.run([binary], env=env).returncode
            finally:
                server.shutdown()
                thread.join()
