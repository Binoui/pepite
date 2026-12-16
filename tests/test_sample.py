import json
import os
import socket
import subprocess
import sys
import tempfile

import pytest

from conftest import make_session, needs_ffmpeg
from pepite.config import Config
from pepite.sample import run_sample


@needs_ffmpeg
def test_desktop_sample_exports_a_double_kill_and_closes(desk, fakes, monkeypatch, tmp_path):
    original = make_session(desk.root)
    cfg = Config.from_env({**desk.env(), "PEPITE_PORT": "1", "PEPITE_T3_PROJECT": "real"})
    monkeypatch.setenv("PEPITE_PORT", "1")
    scratch = tmp_path / "scratch"
    scratch.mkdir()
    monkeypatch.setattr(tempfile, "tempdir", str(scratch))
    fakes("pepite-desktop", f"#!{sys.executable}\n" + """
import json
import os
from http.client import HTTPConnection
from pathlib import Path

port = int(os.environ["PEPITE_PORT"])
assert port not in (1, 8765)

def api(path, body=None):
    conn = HTTPConnection("127.0.0.1", port, timeout=10)
    data = json.dumps(body) if body else None
    conn.request("POST" if body else "GET", f"/api/{path}", data, {"Content-Type": "application/json"})
    with conn.getresponse() as response:
        assert response.status == 200, response.read()
        return json.load(response)

state = api("state")
session, = state["sessions"]
name = session["name"]
timeline = api(f"timeline?name={name}&part=0")
clip = api("export", {"name": name, "part": 0, "start": 6, "end": 12, "label": "Double kill"})
project = api("project", {"title": "Sample", "format": "montage", "clips": [clip["file"]], "brief": ""})
assert not api("prompt", {"id": project["id"], "rev": project["rev"]})["target"]
Path(os.environ["CALLS"], "desktop").write_text(json.dumps([port, state, timeline, clip]))
raise SystemExit(17)
""")
    assert run_sample(cfg, "pepite-desktop") == 17
    port, state, timeline, clip = json.loads((fakes.calls / "desktop").read_text())
    assert os.environ["PEPITE_PORT"] == "1"
    with pytest.raises(ConnectionRefusedError):
        socket.create_connection(("127.0.0.1", port), timeout=1)
    assert not list(scratch.iterdir())
    assert list(desk.root.iterdir()) == [original]
    assert not list(desk.logs.iterdir())

    session, = state["sessions"]
    assert session["kind"] == "mp4" and session["game"]["id"] == "wow"
    assert session["duration"] >= 16 and not session["live"]
    assert session["parts"][0]["summary"]["places"] == [{"name": "WSG", "n": 1}]
    assert timeline["moments"] == [
        {"t": 8, "kind": "kill", "text": "Killed Ember"},
        {"t": 10, "kind": "kill", "text": "Double kill: Frost", "multi": 2},
    ]
    assert state["inbox"] == str(desk.inbox / "sample")
    video = desk.inbox / "sample" / clip["file"]
    assert json.loads(video.with_suffix(".json").read_text()) == clip
    assert [event["who"] for event in clip["events"]] == ["Ember", "Frost"]
    codecs = subprocess.check_output(["ffprobe", "-v", "error", "-show_entries", "stream=codec_name",
                                      "-of", "csv=p=0", str(video)], text=True)
    assert set(codecs.splitlines()) == {"h264", "aac"}


@pytest.mark.parametrize("missing", ["ffmpeg", "ffprobe"])
def test_sample_reports_missing_tools(desk, fakes, monkeypatch, tmp_path, missing):
    if missing == "ffprobe":
        fakes("ffmpeg", "#!/bin/sh\nexit 1\n")
    monkeypatch.setenv("PATH", str(tmp_path / "bin"))
    with pytest.raises(RuntimeError, match=missing):
        run_sample(Config.from_env(desk.env()), "pepite-desktop")


def test_sample_reports_encoder_error(desk, fakes):
    fakes("ffmpeg", "#!/bin/sh\necho 'Unknown encoder libx264' >&2\nexit 1\n")
    fakes("ffprobe", "#!/bin/sh\nexit 1\n")
    with pytest.raises(RuntimeError, match="Unknown encoder libx264"):
        run_sample(Config.from_env(desk.env()), "pepite-desktop")
