import json
import subprocess
import sys

import pytest

from conftest import make_session, needs_ffmpeg

SAMPLE = [sys.executable, "-m", "pepite", "desktop", "--sample"]


@needs_ffmpeg
def test_desktop_sample_exports_a_double_kill_and_closes(desk, fakes, tmp_path):
    original = make_session(desk.root)
    scratch = tmp_path / "scratch"
    scratch.mkdir()
    env = dict(desk.env(), PEPITE_PORT="1", PEPITE_T3_PROJECT="real", TMPDIR=str(scratch))
    for tool in ("systemctl", "systemd-run", "gpu-screen-recorder"):
        fakes(tool, '#!/bin/sh\ntouch "$CALLS/capture"\nexit 1\n')
    fakes("pepite-desktop", f"#!{sys.executable}\n" + """
import json
import os
from pathlib import Path
from pepite.config import Config
from pepite.desk import Desk

assert os.environ["PEPITE_T3_PROJECT"] == ""
d = Desk(Config.from_env())
state = d.state()
session, = state["sessions"]
name = session["name"]
timeline = d.timeline(name, 0)
clip = d.export(name, 0, 6, 12, "Double kill", "Double kill")
project = d.studio.save({"title": "Sample", "format": "montage", "clips": [clip["file"]], "brief": ""})
assert not d.handoff.prepare({"id": project["id"], "rev": project["rev"]})["target"]
Path(os.environ["CALLS"], "desktop").write_text(json.dumps([state, timeline, clip]))
raise SystemExit(17)
""")
    result = subprocess.run(SAMPLE, env=env, capture_output=True, text=True, timeout=30)
    assert result.returncode == 17, result.stderr
    assert not (fakes.calls / "capture").exists()
    state, timeline, clip = json.loads((fakes.calls / "desktop").read_text())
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


@pytest.mark.parametrize("missing", ["pepite-desktop", "ffmpeg", "ffprobe"])
def test_sample_reports_missing_tools(desk, fakes, tmp_path, missing):
    for tool in {"pepite-desktop", "ffmpeg", "ffprobe"} - {missing}:
        fakes(tool, "#!/bin/sh\nexit 1\n")
    env = dict(desk.env(), PATH=str(tmp_path / "bin"))
    result = subprocess.run(SAMPLE, env=env, capture_output=True, text=True, timeout=5)
    assert result.returncode and missing in result.stderr and "Traceback" not in result.stderr


def test_sample_reports_encoder_error(desk, fakes):
    fakes("pepite-desktop", "#!/bin/sh\nexit 1\n")
    fakes("ffmpeg", "#!/bin/sh\necho 'Unknown encoder libx264' >&2\nexit 1\n")
    fakes("ffprobe", "#!/bin/sh\nexit 1\n")
    result = subprocess.run(SAMPLE, env=desk.env(), capture_output=True, text=True, timeout=5)
    assert result.returncode and "Unknown encoder libx264" in result.stderr
    assert "Traceback" not in result.stderr
