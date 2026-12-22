"""The `pepite` command: what the hotkeys and the autostart line run, and the two background services."""

import json
import os
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
from contextlib import closing
from http.client import HTTPConnection, HTTPException
from pathlib import Path

from .config import Config

USAGE = """usage: pepite <command>
  autostart   start the recorder and Pépite in the background (only on $PEPITE_HOST, if set)
  open        open Clipper in the browser without starting capture (Alt+F10)
  desktop     open the optional native Clipper without starting capture
  desktop --sample   try a synthetic WoW double kill in a private desktop window
  tag         tag this moment of the live session, right after a play worth clipping (Alt+F12)
  split       start a new part of the live session; no gap, it is only a mark (Alt+F11)
  retag       add the game's moments to clips that were exported without them
  retag --gameplay  create or refresh local WoW clip companions from logs and addon saves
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


def start_unit(unit: str) -> None:
    if subprocess.run(["systemctl", "--user", "is-active", "--quiet", unit]).returncode == 0:
        return
    command, needs = SERVICES[unit]
    settings = [k for k in os.environ if k.startswith(("PEPITE_", "CLIPDESK_", "GSR_"))]
    keep = [x for k in needs + settings if k in os.environ for x in ("-E", k)]
    subprocess.run(["systemd-run", "--user", f"--unit={unit}", "--collect", "-q", *keep,
                    sys.executable, "-m", "pepite", command])


def ensure_capture(cfg: Config) -> None:
    subprocess.run(["systemctl", "--user", "stop", *OLD_SERVICES], stderr=subprocess.DEVNULL)
    for unit in SERVICES:
        start_unit(unit)
    for _ in range(10):
        try:
            ask(cfg, "/api/state")
            return
        except (OSError, ValueError):
            time.sleep(0.3)


def editor_ready(port: int) -> bool:
    """Return False only when nothing is listening. An incompatible listener blocks startup."""
    hint = "Check the service or set PEPITE_PORT to a free port."
    try:
        with closing(HTTPConnection("127.0.0.1", port, timeout=5)) as conn:
            try:
                conn.connect()
            except ConnectionRefusedError:
                return False
            conn.request("GET", "/api/state")
            with conn.getresponse() as response:
                if not 200 <= response.status < 300:
                    sys.exit(f"Port {port} returned HTTP {response.status} for /api/state. {hint}")
                state = json.load(response)
    except (OSError, HTTPException, ValueError, OverflowError, RecursionError):
        sys.exit(f"Cannot read Pépite state on port {port}. {hint}")
    match state:
        case {"sessions": list(), "clips": list(), "projects": list(), "inbox": str()} if "error" not in state:
            return True
    sys.exit(f"Incompatible Pépite state on port {port}. {hint}")


def ensure_editor(cfg: Config) -> None:
    if not 1 <= cfg.port <= 65535:
        sys.exit("Set PEPITE_PORT to a port between 1 and 65535.")
    if editor_ready(cfg.port):
        return
    try:
        start_unit("pepite")
    except OSError as e:
        sys.exit(f"Cannot start Pépite on port {cfg.port} ({e}). Run 'pepite serve' in another terminal.")
    deadline = time.monotonic() + 3
    while time.monotonic() < deadline:
        if editor_ready(cfg.port):
            return
        time.sleep(0.1)
    sys.exit(f"Pépite did not start on port {cfg.port}. Run 'pepite serve' in another terminal.")


def hotkey(cfg: Config, path: str, said, icon: str, ms: int) -> None:
    """Ask Pépite to do something to the live session and say how it went in a notification."""
    ensure_capture(cfg)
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
    try:
        cfg = Config.from_env()
    except (ValueError, OverflowError):
        sys.exit("Check that PEPITE_PORT is an integer and PEPITE_CAP_GB is a number.")
    match sys.argv[1:]:
        case ["autostart"]:
            if here(cfg):
                ensure_capture(cfg)
        case ["open"]:
            binary = shutil.which("xdg-open")
            if not binary:
                sys.exit("Install xdg-utils to open Clipper with xdg-open.")
            ensure_editor(cfg)
            try:
                subprocess.run([binary, f"http://127.0.0.1:{cfg.port}/#quick"], check=True)
            except (OSError, subprocess.CalledProcessError) as e:
                sys.exit(f"Cannot launch xdg-open ({e}).")
        case ["desktop"] | ["desktop", "--sample"]:
            binary = shutil.which("pepite-desktop")
            if not binary:
                sys.exit("Install pepite-desktop first. See the native Clipper instructions in the README.")
            if sys.argv[2:]:
                from .sample import run_sample
                try:
                    sys.exit(run_sample(cfg, binary))
                except (OSError, RuntimeError) as e:
                    sys.exit(f"Cannot open the sample. {e}")
            ensure_editor(cfg)
            try:
                os.execl(binary, binary)
            except OSError as e:
                sys.exit(f"Cannot launch pepite-desktop ({e}).")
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
        case ["retag"] | ["retag", "--gameplay"]:
            from .desk import Desk
            Desk(cfg).retag(companions="--gameplay" in sys.argv[2:])
        case ["setup", "cs2"]:
            from .games.cs2.collect import setup
            try:
                print(setup(cfg))
            except (OSError, ValueError) as e:
                sys.exit(str(e))
        case _:
            sys.exit(USAGE)
