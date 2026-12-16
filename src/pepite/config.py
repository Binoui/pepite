"""Every setting, read once from the environment. The README's table lists them."""

import os
from dataclasses import dataclass
from pathlib import Path

_AUTHOR_INBOX = Path.home() / "Documents/projects/wow-videos/inbox"
_AUTHOR_WOW = (Path.home() / ".local/share/Steam/steamapps/compatdata/3603117959/pfx/drive_c"
               / "Program Files (x86)/World of Warcraft")


def _default_inbox() -> Path:
    if _AUTHOR_INBOX.is_dir():
        return _AUTHOR_INBOX
    old = Path.home() / "Videos/clipdesk"  # the default before the rename
    return old if old.is_dir() else Path.home() / "Videos/pepite"


@dataclass(frozen=True)
class Config:
    sessions: Path  # PEPITE_DIR: where sessions are recorded
    inbox: Path     # PEPITE_INBOX: where exported clips go
    wow: Path       # PEPITE_WOW: the WoW install folder, for its combat logs
    port: int       # PEPITE_PORT
    cap: int        # PEPITE_CAP_GB, in bytes: the oldest sessions are deleted past this
    proc: str | None  # PEPITE_PROC: override the WoW process whose presence starts a recording
    host: str       # PEPITE_HOST: autostart only on the machine with this hostname
    monitor: str    # GSR_MONITOR: the monitor to record
    audio: str | None  # PEPITE_AUDIO: override the WoW PipeWire application whose sound is recorded
    cs2: Path | None  # PEPITE_CS2: the CS2 install folder, when Steam's library list misses it
    cs2_port: int | None  # PEPITE_CS2_PORT: loopback port for CS2 Game State Integration POSTs
    cs2_proc: str | None  # PEPITE_CS2_PROC: override the CS2 process whose presence starts a recording
    home: Path      # HOME: user home for Steam discovery and the CS2 auth token
    t3_project: str = ""

    @classmethod
    def from_env(cls, env=os.environ) -> "Config":
        def get(name: str, default=None):
            # shortcut: CLIPDESK_* is the name from before the rename; drop it once nobody's config uses it
            return env.get(f"PEPITE_{name}", env.get(f"CLIPDESK_{name}", default))

        home = Path(env["HOME"]) if env.get("HOME") else Path.home()
        sessions = get("DIR")
        if sessions is None:
            old = Path("/mnt/storage/wow-sessions")
            sessions = old if old.is_dir() else home / "Videos/wow-sessions"
        try:
            cs2_port = int(get("CS2_PORT") or "8766")
        except ValueError:
            cs2_port = None
        return cls(
            sessions=Path(sessions),
            inbox=Path(get("INBOX", _default_inbox())),
            wow=Path(get("WOW", _AUTHOR_WOW)),
            port=int(get("PORT", "8765")),
            cap=int(float(get("CAP_GB", "120")) * 1024 ** 3),
            proc=get("PROC"),
            host=get("HOST", ""),
            monitor=env.get("GSR_MONITOR", ""),
            audio=get("AUDIO"),
            cs2=Path(get("CS2")) if get("CS2") else None,
            cs2_port=cs2_port,
            cs2_proc=get("CS2_PROC"),
            home=home,
            t3_project=get("T3_PROJECT", "").strip(),
        )
