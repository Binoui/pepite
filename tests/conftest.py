"""What the tests share: throwaway sessions, game log writers, and Pépite serving them.

The API tests talk to a real server process over HTTP, so they hold whatever the code behind it looks like.
"""

import http.client
import json
import os
import shutil
import socket
import stat
import subprocess
import sys
import time
import urllib.error
import urllib.request
import zlib
from datetime import datetime
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parent.parent
STANDIN_GSR = Path(__file__).resolve().parent / "standin_gsr.py"
SERVE = [sys.executable, "-m", "pepite", "serve"]
RETAG = [sys.executable, "-m", "pepite", "retag"]


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def make_steam_cs2(home: Path, *, library: Path | None = None, legacy: bool = False) -> tuple[Path, Path]:
    """Create a fake Steam library under home with CS2's game/csgo/cfg directory."""
    steam = home / ".local/share/Steam"
    lib = steam if library is None else library
    cs2 = lib / "steamapps/common/Counter-Strike Global Offensive"
    cfg_dir = cs2 / "game/csgo/cfg"
    cfg_dir.mkdir(parents=True, exist_ok=True)
    vdf = steam / "steamapps/libraryfolders.vdf"
    vdf.parent.mkdir(parents=True, exist_ok=True)
    if legacy:
        vdf.write_text(f'"LibraryFolders"\n{{\n\t"1"\t"{lib}"\n}}\n', encoding="utf-8")
    else:
        vdf.write_text(
            '"libraryfolders"\n{\n\t"0"\n\t{\n'
            f'\t\t"path"\t\t"{lib}"\n'
            '\t\t"apps"\n\t\t{\n\t\t\t"730"\t\t"38000000000"\n\t\t}\n'
            '\t}\n}\n',
            encoding="utf-8",
        )
    return cs2, cfg_dir / "gamestate_integration_pepite.cfg"

START = datetime(2026, 11, 20, 20, 0, 0).timestamp()  # when the test session's folder was named
SKEW = 0.4  # the first frame comes this long after the folder is named
T0 = START + SKEW  # wall-clock time of the first frame

ME = ("Player-1-0000000A", "Me-Realm-PvP-EU", 0x511)
FFMPEG = shutil.which("ffmpeg") and shutil.which("ffprobe")
needs_ffmpeg = pytest.mark.skipif(not FFMPEG, reason="needs ffmpeg and ffprobe")


def session_name(start: float) -> str:
    return datetime.fromtimestamp(start).strftime("%Y-%m-%d_%H-%M-%S")


def folder_size(d: Path) -> int:
    return sum(f.stat().st_size for f in d.iterdir() if f.is_file())


def make_session(root: Path, lengths=(6.0,) * 6, *, start=START, closed=True, splits=(), tags=(), skew=SKEW,
                 game=None) -> Path:
    """A session folder with a playlist and placeholder pieces. tags are wall-clock times."""
    d = root / session_name(start)
    d.mkdir(parents=True)
    lines = ["#EXTM3U", "#EXT-X-VERSION:7", "#EXT-X-TARGETDURATION:7", "#EXT-X-MEDIA-SEQUENCE:0",
             "#EXT-X-PLAYLIST-TYPE:EVENT", '#EXT-X-MAP:URI="init.mp4"']
    (d / "init.mp4").write_bytes(b"i" * 100)
    for i, length in enumerate(lengths):
        lines += [f"#EXTINF:{length:.6f},", f"seg{i:05d}.m4s"]
        (d / f"seg{i:05d}.m4s").write_bytes(bytes([65 + i % 26]) * 1000)
    if closed:
        lines.append("#EXT-X-ENDLIST")
    (d / "index.m3u8").write_text("\n".join(lines) + "\n")
    elapsed = 0.0
    for i, length in enumerate(lengths):
        elapsed += length
        written = start + skew + elapsed
        os.utime(d / f"seg{i:05d}.m4s", (written, written))
    if splits:
        (d / "splits").write_text("".join(f"{s}\n" for s in splits))
    if tags:
        (d / "tags").write_text("".join(f"{t:.3f}\n" for t in tags))
    if game is not None:
        (d / "game").write_text(game + "\n")
    return d


def unit(who) -> str:
    guid, name, flags = who
    return f'{guid},"{name}",{flags:#x},0x80000000'


def foe(name: str) -> tuple:
    return (f"Player-2-{zlib.crc32(name.encode()):08X}", f"{name}-Other-PvP-EU", 0x548)


def friend(name: str, raid=False) -> tuple:
    return (f"Player-3-{zlib.crc32(name.encode()):08X}", f"{name}-Realm-PvP-EU", 0x514 if raid else 0x512)


MOB = ("Creature-0-7090-1-102618-5244-00008E9055", "Zukk'ash Stinger", 0x10A48)
ADVANCED = "0000000000000000,3090,3119,188,0,2798,0,0,0,1,0,0,0,-5371.71,80.41,1444,6.1903,46"


class CombatLog:
    """Writes a WoWCombatLog file the way WoW does. Every time is a wall-clock time."""

    def __init__(self, logs: Path, opened: float):
        self.path = logs / f"WoWCombatLog-{datetime.fromtimestamp(opened):%m%d%y_%H%M%S}.txt"
        self.lines: list[tuple[float, str]] = []
        self.add(opened, "COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,1.60.1,PROJECT_ID,18")

    def add(self, at: float, body: str) -> "CombatLog":
        self.lines.append((at, body))
        return self

    def zone(self, at, instance, name):
        return self.add(at, f'ZONE_CHANGE,{instance},"{name}",0')

    def seen(self, at, who):
        return self.add(at, f'SPELL_AURA_APPLIED,{unit(who)},{unit(who)},1953,"Blink",0x40,BUFF')

    def hit(self, at, amount, spell="Frostbolt", crit=False, target=MOB):
        return self.add(at, f'SPELL_DAMAGE,{unit(ME)},{unit(target)},116,"{spell}",0x10,{target[0]},{ADVANCED},'
                            f'{amount},{amount},-1,16,0,0,0,{"1" if crit else "nil"},nil,nil,ST')

    def taken(self, at, amount, source=MOB):
        return self.add(at, f'SWING_DAMAGE,{unit(source)},{unit(ME)},{source[0]},{ADVANCED},'
                            f'{amount},{amount},-1,1,0,0,0,nil,nil,nil')

    def heal(self, at, amount, over=0):
        return self.add(at, f'SPELL_HEAL,{unit(ME)},{unit(ME)},1260198,"Touch of the Grave",0x20,{ME[0]},{ADVANCED},'
                            f'{amount},{amount},{over},0,nil')

    def kill(self, at, who):
        return self.add(at, f"PARTY_KILL,{unit(ME)},{unit(who)},0")

    def died(self, at, who):
        return self.add(at, f"UNIT_DIED,0000000000000000,nil,0x80000000,0x80000000,{unit(who)},0")

    def interrupt(self, at, who, spell="Holy Light"):
        return self.add(at, f'SPELL_INTERRUPT,{unit(ME)},{unit(who)},2139,"Counterspell",0x40,10329,"{spell}",2')

    def boss(self, start, end, name, ok=True):
        self.add(start, f'ENCOUNTER_START,2732,"{name}",1,5,389')
        return self.add(end, f'ENCOUNTER_END,2732,"{name}",1,5,{1 if ok else 0},53847')

    def write(self) -> Path:
        out = []
        for at, body in sorted(self.lines, key=lambda x: x[0]):
            whole = int(at)
            d = datetime.fromtimestamp(whole)
            out.append(f"{d.month}/{d.day}/{d.year} {d:%H:%M:%S}.{round((at - whole) * 10000):04d}  {body}\n")
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.path.write_text("".join(out))
        return self.path


class Events:
    """Write a session's game events in the order they arrive."""

    def __init__(self, session: Path):
        self.path = session / "events.jsonl"
        self.lines: list[dict] = []

    def add(self, at: float, kind: str, **fields) -> "Events":
        self.lines.append({"at": at, "kind": kind, **fields})
        return self

    def write(self) -> Path:
        self.path.write_text("".join(json.dumps(event) + "\n" for event in self.lines), encoding="utf-8")
        return self.path


class Response:
    def __init__(self, status: int, headers, body: bytes):
        self.status, self.headers, self.body = status, headers, body

    def json(self):
        return json.loads(self.body)


def upload(desk, endpoint, data, **headers):
    conn = http.client.HTTPConnection("127.0.0.1", desk.port, timeout=15)
    try:
        conn.request("POST", "/api/" + endpoint, data, {"Content-Type": "application/octet-stream", **headers})
        conn.sock.shutdown(socket.SHUT_WR)
        response = conn.getresponse()
        return Response(response.status, response.headers, response.read())
    finally:
        conn.close()


class Desk:
    """Pépite on throwaway folders. The server starts on the first request, so set the files up first."""

    def __init__(self, tmp: Path):
        self.root, self.inbox, self.wow = tmp / "sessions", tmp / "inbox", tmp / "wow"
        self.logs = self.wow / "Logs"
        self.root.mkdir()
        self.logs.mkdir(parents=True)
        self.cap_gb = "120"
        self.proc = None
        self.port = free_port()

    def env(self) -> dict:
        return {**os.environ, "PEPITE_DIR": str(self.root), "PEPITE_INBOX": str(self.inbox),
                "PEPITE_WOW": str(self.wow), "PEPITE_PORT": str(self.port), "PEPITE_CAP_GB": self.cap_gb}

    def start(self) -> None:
        self.proc = subprocess.Popen(SERVE, env=self.env(), cwd=self.root)
        for _ in range(100):
            try:
                with socket.create_connection(("127.0.0.1", self.port), timeout=0.2):
                    return
            except OSError:
                time.sleep(0.05)
        raise RuntimeError("Pépite did not start")

    def stop(self) -> None:
        if self.proc:
            self.proc.terminate()
            self.proc.wait(5)

    def request(self, path: str, body=None, headers=None) -> Response:
        if not self.proc:
            self.start()
        data = None if body is None else json.dumps(body).encode()
        req = urllib.request.Request(f"http://127.0.0.1:{self.port}{path}", data=data, headers=headers or {})
        try:
            with urllib.request.urlopen(req, timeout=20) as r:
                return Response(r.status, r.headers, r.read())
        except urllib.error.HTTPError as e:
            return Response(e.code, e.headers, e.read())

    def get(self, path: str, **headers) -> Response:
        return self.request(path, headers=headers)

    def post(self, path: str, body=None) -> Response:
        return self.request(path, body=body or {})

    def run(self, cmd: list[str]) -> str:
        return subprocess.run(cmd, env=self.env(), cwd=self.root, capture_output=True, text=True, check=True).stdout


@pytest.fixture
def fakes(tmp_path, monkeypatch):
    """A folder at the front of PATH for stand-in programs; each call is written to <calls>/<program>."""
    bin_dir, calls = tmp_path / "bin", tmp_path / "calls"
    bin_dir.mkdir()
    calls.mkdir()
    monkeypatch.setenv("PATH", f"{bin_dir}:{os.environ['PATH']}")
    monkeypatch.setenv("CALLS", str(calls))

    def add(name: str, script: str) -> None:
        f = bin_dir / name
        f.write_text(script)
        f.chmod(f.stat().st_mode | stat.S_IEXEC)

    add.calls = calls
    return add


@pytest.fixture
def desk(tmp_path):
    d = Desk(tmp_path)
    yield d
    d.stop()


MEDIA_COMMAND = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y",
                 "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=30", "-f", "lavfi", "-i", "sine=frequency=440",
                 "-c:v", "libx264", "-preset", "ultrafast", "-g", "30", "-keyint_min", "30", "-sc_threshold", "0",
                 "-pix_fmt", "yuv420p", "-c:a", "aac"]


def make_hls(out: Path, seconds: int) -> None:
    out.mkdir()
    subprocess.run([*MEDIA_COMMAND, "-t", str(seconds), "-f", "hls", "-hls_time", "6", "-hls_list_size", "0",
                    "-hls_playlist_type", "event", "-hls_segment_type", "fmp4", "-hls_fmp4_init_filename", "init.mp4",
                    "-hls_segment_filename", str(out / "seg%05d.m4s"), str(out / "index.m3u8")], check=True)


@pytest.fixture(scope="session")
def media(tmp_path_factory) -> Path:
    """Real footage, made once: an HLS session folder (four 6 s pieces, a keyframe every second) and a 20 s mp4."""
    out = tmp_path_factory.mktemp("media")
    make_hls(out / "hls", 24)
    subprocess.run([*MEDIA_COMMAND, "-t", "20", str(out / "old.mp4")], check=True)
    return out


def use_media(media: Path, root: Path, *, start=START, splits=(), game=None) -> Path:
    """Copy the real HLS session into root as the session that started at `start`."""
    d = root / session_name(start)
    shutil.copytree(media / "hls", d)
    lines = (d / "index.m3u8").read_text().splitlines()
    elapsed = 0.0
    for i, line in enumerate(lines[:-1]):
        if line.startswith("#EXTINF:"):
            elapsed += float(line[8:].split(",")[0])
            written = start + SKEW + elapsed
            os.utime(d / lines[i + 1].strip(), (written, written))
    if splits:
        (d / "splits").write_text("".join(f"{s}\n" for s in splits))
    if game is not None:
        (d / "game").write_text(game + "\n")
    return d
