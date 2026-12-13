"""The `pepite` command: what the hotkeys and the autostart line run, and the two background services."""

import json
import os
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

from .config import Config

USAGE = """usage: pepite <command>
  autostart   start the recorder and Pépite in the background (only on $PEPITE_HOST, if set)
  open        start both if they aren't running, then open Clipper (Alt+F10)
  desktop     start both and open the optional native Clipper
  tag         tag this moment of the live session, right after a play worth clipping (Alt+F12)
  split       start a new part of the live session; no gap, it is only a mark (Alt+F11)
  retag       add the game's moments to clips that were exported without them
  setup cs2   install Counter-Strike 2's Game State Integration config
  watch       the recorder itself (autostart runs it as the pepite-recorder service)
  serve       Pépite's page (autostart runs it as the pepite service)"""

# service -> the command it runs and what it needs from this session besides the settings
SERVICES = {"pepite-recorder": ("watch", ["WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "HYPRLAND_INSTANCE_SIGNATURE", "PATH"]),
            "pepite": ("serve", ["PATH"])}
OLD_SERVICES = ["wow-recorder", "clipdesk"]  # shortcut: their names before the rename; drop once nobody runs them


def ask(cfg: Config, path: str, post=False) -> dict:
    req = urllib.request.Request(f"http://127.0.0.1:{cfg.port}{path}", data=b"{}" if post else None)
    try:
        with urllib.request.urlopen(req, timeout=5) as r:
            return json.loads(r.read())
    except urllib.error.HTTPError as e:
        return json.loads(e.read())


def ensure(cfg: Config) -> None:
    """Start the services that aren't running, with every PEPITE_* and GSR_* setting of this session, and
    wait for Pépite to answer."""
    settings = [k for k in os.environ if k.startswith(("PEPITE_", "CLIPDESK_", "GSR_"))]
    subprocess.run(["systemctl", "--user", "stop", *OLD_SERVICES], stderr=subprocess.DEVNULL)
    for unit, (command, needs) in SERVICES.items():
        if subprocess.run(["systemctl", "--user", "is-active", "--quiet", unit]).returncode != 0:
            keep = [x for k in needs + settings if k in os.environ for x in ("-E", k)]
            subprocess.run(["systemd-run", "--user", f"--unit={unit}", "--collect", "-q", *keep,
                            sys.executable, "-m", "pepite", command])
    for _ in range(10):
        try:
            ask(cfg, "/api/state")
            return
        except (OSError, ValueError):
            time.sleep(0.3)


def hotkey(cfg: Config, path: str, said, icon: str, ms: int) -> None:
    """Ask Pépite to do something to the live session and say how it went in a notification."""
    ensure(cfg)
    try:
        answer = ask(cfg, path, post=True)
        text = answer["error"] if "error" in answer else said(answer)
    except (OSError, ValueError, KeyError):
        text = "Pépite not answering"
    subprocess.Popen(["notify-send", "-a", "Pépite", "-t", str(ms), "-i", icon, text])


def here(cfg: Config) -> bool:
    try:
        return not cfg.host or Path("/etc/hostname").read_text().strip() == cfg.host
    except OSError:
        return False


def main() -> None:
    cfg = Config.from_env()
    match sys.argv[1:]:
        case ["autostart"]:
            if here(cfg):
                ensure(cfg)
        case ["open"]:
            ensure(cfg)
            subprocess.run(["xdg-open", f"http://127.0.0.1:{cfg.port}/#quick"])
        case ["desktop"]:
            binary = shutil.which("pepite-desktop")
            if not binary:
                sys.exit("Install pepite-desktop first. See the native Clipper instructions in the README.")
            ensure(cfg)
            os.execl(binary, binary)
        case ["tag"]:
            hotkey(cfg, "/api/tag", lambda r: f"Tagged ({r['count']} this session)", "bookmark-new", 1500)
        case ["split"]:
            hotkey(cfg, "/api/split", lambda r: f"Part {r['part'] + 1} started", "media-record", 2500)
        case ["watch"]:
            from .recorder import watch
            watch(cfg)
        case ["serve"]:
            from .desk import Desk
            from .server import serve
            serve(Desk(cfg))
        case ["retag"]:
            from .desk import Desk
            Desk(cfg).retag()
        case ["setup", "cs2"]:
            from .games.cs2.collect import setup
            try:
                print(setup(cfg))
            except (OSError, ValueError) as e:
                sys.exit(str(e))
        case _:
            sys.exit(USAGE)
