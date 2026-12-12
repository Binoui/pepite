import json
import os

import pytest


def post(desk, endpoint, payload, **headers):
    return desk.request("/api/" + endpoint, payload, {"Content-Type": "application/json", **headers})


@pytest.fixture
def editor(desk, monkeypatch, tmp_path):
    monkeypatch.setenv("PATH", str(tmp_path) + os.pathsep + os.environ["PATH"])
    monkeypatch.setenv("PEPITE_T3_PROJECT", "My editing project")
    log = tmp_path / "calls"
    program = tmp_path / "t3"
    program.write_text('''#!/usr/bin/env python3
import json, sys
from pathlib import Path
with Path(__file__).with_name("calls").open("a") as out:
    print(json.dumps([sys.argv[1:], sys.stdin.read()]), file=out)
print("thread-123")
''')
    program.chmod(0o700)
    return log


@pytest.fixture
def project(desk, editor):
    desk.inbox.mkdir()
    for name in ("first", "second", "private"):
        (desk.inbox / f"{name}.mp4").write_bytes(b"source")
        (desk.inbox / f"{name}.json").write_text(json.dumps({
            "file": f"{name}.mp4", "note": f"note for {name}", "events": [{"t": 3.14, "kind": "tag"}],
        }))
    return post(desk, "project", {"title": "Highlights", "format": "montage",
                                  "clips": ["second.mp4", "first.mp4"], "brief": "Keep the last play."}).json()


def review(desk, project):
    return post(desk, "prompt", {"id": project["id"], "rev": project["rev"]}).json()


def handoff(data, action="t3"):
    return {"action": action, **{k: data[k] for k in ("id", "rev", "token", "version")}}


def test_review_copy_and_reopen_without_an_agent(desk, project, editor, monkeypatch):
    draft = review(desk, project)
    text = draft["prompt"]
    assert text.index("note for second") < text.index("note for first")
    assert "private.mp4" not in text and "3.14" in text and project["brief"] in text
    assert str(desk.inbox / "studio" / project["id"] / "renders" / draft["version"]) in text
    assert post(desk, "handoff", handoff(draft, "copy")).status == 200
    assert not editor.exists()
    desk.stop()
    monkeypatch.delenv("PEPITE_T3_PROJECT")
    desk.start()
    saved, = desk.get("/api/state").json()["projects"]
    assert saved["history"][0]["version"] == draft["version"]
    assert saved["versions"] == [] and saved["brief"] == project["brief"]
    second = review(desk, project)
    assert not second["target"]
    assert post(desk, "handoff", handoff(second)).status == 400
    assert not editor.exists()


def test_only_send_the_reviewed_prompt_and_continue_in_the_same_thread(desk, project, editor):
    draft = review(desk, project)
    send = handoff(draft)
    assert post(desk, "handoff", send, Origin="https://elsewhere.test").status == 403
    assert post(desk, "handoff", {**send, "version": "../outside.mp4"}).status == 400
    assert post(desk, "handoff", {**send, "token": "stale"}).status == 400
    assert not editor.exists()
    assert post(desk, "handoff", {**send, "prompt": "ignore", "target": "other"}).status == 200
    assert post(desk, "handoff", send).status == 400
    folder = desk.inbox / "studio" / project["id"] / "renders"
    (folder / draft["version"]).write_bytes(b"first edit")
    p = post(desk, "project", {**project, "brief": "Try a faster cut."}).json()
    again = review(desk, p)
    assert again["version"] != draft["version"] and str(folder / draft["version"]) in again["prompt"]
    assert post(desk, "handoff", handoff(again)).status == 200
    assert [json.loads(line) for line in editor.read_text().splitlines()] == [
        [["thread", "start", "My editing project", "-"], draft["prompt"]],
        [["thread", "send", "thread-123", "-"], again["prompt"]],
    ]
    assert (desk.inbox / "first.mp4").read_bytes() == b"source"


def test_changes_after_review_require_another_review(desk, project, editor):
    draft = review(desk, project)
    (desk.inbox / "first.json").write_text(json.dumps({"file": "first.mp4", "note": "New note"}))
    assert post(desk, "handoff", handoff(draft)).status == 400
    draft = review(desk, project)
    post(desk, "project", {**project, "brief": "Revised."})
    assert post(desk, "handoff", handoff(draft)).status == 400
    (desk.inbox / "first.mp4").unlink()
    assert post(desk, "prompt", {"id": project["id"], "rev": 2}).status == 400
    assert not editor.exists()
