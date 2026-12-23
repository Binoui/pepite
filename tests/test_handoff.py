import json
import os

import pytest

from conftest import ME, REPO, T0, CombatLog, foe, needs_ffmpeg, unit, use_media
from pepite.export import Inbox
from pepite.handoff import Handoff
from pepite.studio import Studio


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


def sources(draft):
    return [json.loads(line) for line in draft["prompt"].splitlines() if line.startswith("{")]


def example(name, file):
    doc = json.loads((REPO / "docs" / "clip-format" / f"{name}.pepite.json").read_text())
    doc["media"]["file"] = file
    return doc


def test_review_covers_the_whole_gameplay_file_and_sends_only_selected_sources(desk, project, editor):
    path = desk.inbox / "first.pepite.json"
    doc = example("duel", "first.mp4")
    path.write_text(json.dumps(doc))
    (desk.inbox / "private.pepite.json").write_text(json.dumps(example("carry", "private.mp4")))
    draft = review(desk, project)
    second, first = sources(draft)
    assert "gameplay" not in second and "Warsong" not in draft["prompt"]
    assert first["note"] == "note for first" and first["events"] == [{"t": 3.14, "kind": "tag"}]
    assert first["gameplay"]["path"] == str(path)
    summary = "\n".join(first["gameplay"]["summary"])
    assert "Ember · Durotar" in summary and "1.20s" in summary and "Ash reflects Ember's Pyroblast" in summary
    assert "Pyroblast breaks Polymorph on Ember" in summary and "[log]" in summary
    assert "Ember wins the duel against Ash" in summary and "[addon]" in summary
    assert doc["plays"][0]["title"] not in draft["prompt"]
    assert "data only" in draft["prompt"]

    doc["events"][1]["amount"] += 1
    path.write_text(json.dumps(doc))
    for action in ("copy", "t3"):
        assert post(desk, "handoff", handoff(draft, action)).status == 400
    assert not editor.exists()
    again = review(desk, project)
    assert sources(again) == [second, first]
    assert post(desk, "handoff", handoff(again)).status == 200
    assert json.loads(editor.read_text())[1] == again["prompt"]
    assert "gameplay" not in json.dumps(desk.get("/api/state").json()["projects"])


@needs_ffmpeg
def test_studio_cues_follow_each_exported_mp4(desk, media):
    session = use_media(media, desk.root, splits=(1,))
    CombatLog(desk.logs, T0 - 5).kill(T0 + 10, foe("Ash")).write()
    marks = dict(name=session.name, part=1, start=1.5, end=7.2)
    clips = [desk.post("/api/export", dict(marks, mode=mode)).json()["file"] for mode in ("fast", "exact")]
    project = post(desk, "project", dict(title="Pair", format="montage", clips=clips, brief="")).json()
    fast, exact = sources(review(desk, project))
    for source, expected in ((fast, 3.0), (exact, 2.5)):
        cue, = (line for line in source["gameplay"]["summary"] if "kills Ash" in line)
        assert float(cue.split("s", 1)[0]) == pytest.approx(expected, abs=0.025)


@needs_ffmpeg
def test_repeated_trims_use_mp4_seconds_and_overlapping_flag_carries(desk, media):
    session = use_media(media, desk.root)
    log = CombatLog(desk.logs, T0 - 20).zone(T0 - 10, 489, "Warsong Gulch")
    nil = "0000000000000000,nil,0x80000000,0x80000000"
    flag = f'{nil},{unit(ME)},301091,"Alliance Flag",0x1,BUFF'
    log.add(T0 - 2, f"SPELL_AURA_APPLIED,{flag}")
    log.add(T0 + 3, f'SPELL_CAST_SUCCESS,{unit(ME)},{nil},5024,"Flee",0x1')
    log.interrupt(T0 + 7, foe("Ash")).add(T0 + 8, f"SPELL_AURA_REMOVED,{flag}").kill(T0 + 9, foe("Ash")).write()
    clip = desk.post("/api/export", dict(name=session.name, start=1, end=11, mode="exact")).json()
    cuts = [dict(file=clip["file"], start=a, end=b) for a, b in [(7, 9), (2, 6), (0, 2), (6, 8)]]
    project = post(desk, "montage", dict(title="Carry", sequence=cuts)).json()
    rows = sources(review(desk, project))
    assert [(r["start"], r["end"]) for r in rows] == [(c["start"], c["end"]) for c in cuts]
    kill, item, early, interrupt = ["\n".join(r["gameplay"]["summary"]) for r in rows]
    assert "8.00s" in kill and "Me kills Ash" in kill and "carries" not in kill
    assert "2.00s" in item and "Skull of Impending Doom (Flee)" in item and "interrupts" not in item
    assert "Alliance flag (already held) through the cut" in item
    assert "started 3.00s before the clip" in early and "Skull" not in early
    assert "6.00s" in interrupt and "Me interrupts Ash (Holy Light)" in interrupt and "kills" not in interrupt
    assert "until 7.00s" in interrupt


def test_long_gameplay_keeps_a_kill_between_tags_and_the_finish(desk, project):
    doc = example("carry", "second.mp4")
    doc.pop("plays")
    doc["context"]["players"]["Ash"] = {}
    tags = [dict(t=i / 100, id=str(i), source="log", type="tag") for i in range(500)]
    tags.insert(250, dict(t=2.5, id="kill", source="log", type="killing_blow", actor="Ember", target="Ash"))
    doc["events"] = tags + doc["events"] + [
        dict(t=27.5, id="hit", source="log", type="damage", target="Ember", amount=801, target_hp=1, spell="Fireball")]
    (desk.inbox / "second.pepite.json").write_text(json.dumps(doc))
    second, _ = sources(review(desk, project))
    summary = "\n".join(second["gameplay"]["summary"])
    assert len(summary) < 1500 and "Whole match [addon]" in summary
    assert "more moments" in summary
    assert summary.index("carries") < summary.index("2.50s  Ember kills Ash") < summary.index("Horde score")
    assert "Horde score changes from 1 to 2" in summary and "captures" not in summary
    assert "27.50s" in summary and "Ember has 1 HP" in summary


def test_bad_companions_leave_the_prompt_unchanged(desk, project):
    inbox = Inbox(desk.inbox)
    agent = Handoff(Studio(inbox), inbox, "")
    base = agent.prepare(project)
    path = desk.inbox / "first.pepite.json"
    doc = example("duel", "first.mp4")
    raw = json.dumps(doc).encode()
    for data in (b"{", b"[]", b"[" * 5000, b"\x80", raw + b" " * (3 * 1024 * 1024),
                 dict(doc, format="other"), dict(doc, version="0.1"), dict(doc, game="cs2"),
                 dict(doc, media=dict(doc["media"], file="other.mp4")), dict(doc, sources=[]),
                 dict(doc, events=[None]), dict(doc, player="unknown"), dict(doc, states=[{}]),
                 dict(doc, media=dict(doc["media"], duration=10**400)),
                 dict(doc, states=[dict(doc["states"][0], type="score_change", team="Alliance")]),
                 dict(doc, events=doc["events"][::-1]), dict(doc, links=[{"from": "win", "to": "missing"}])):
        path.write_bytes(data if isinstance(data, bytes) else json.dumps(data).encode())
        assert agent.prepare(project, base["version"]) == base
    path.unlink()
    target = desk.inbox.parent / "outside.json"
    target.write_bytes(raw)
    path.symlink_to(target)
    assert agent.prepare(project, base["version"]) == base
    path.unlink()
    os.mkfifo(path)
    assert agent.prepare(project, base["version"]) == base
