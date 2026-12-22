# /// script
# requires-python = ">=3.10"
# dependencies = ["jsonschema>=4.22,<5"]
# ///
"""Check one draft sidecar and print the suggested plays. No video needed."""

import json
import sys
from pathlib import Path

from jsonschema import Draft202012Validator

if len(sys.argv) != 2:
    sys.exit("Usage: uv run --script read.py CLIP.pepite.json")

schema = json.loads(Path(__file__).with_name("schema.json").read_text())
clip = json.loads(Path(sys.argv[1]).read_text())
for error in Draft202012Validator(schema).iter_errors(clip):
    sys.exit(f"{error.json_path}: {error.message}")

duration = clip["media"]["duration"]
context = clip["context"]
players = context["players"]
sources = clip["sources"]
match = context.get("match")
if clip["player"] not in players or context.get("opponent", clip["player"]) not in players:
    sys.exit("Unknown player or opponent")
for fact in context.get("items", []) + ([match] if match else []):
    if fact["source"] not in sources:
        sys.exit(f"Unknown context source {fact['source']}")

anchors = {}
previous = 0
for event in clip["events"]:
    if not previous <= event["t"] < duration:
        sys.exit(f"{event['id']}: event out of order or outside clip")
    previous = event["t"]
    if event["type"] in ("duel_win", "killing_blow") and event["actor"] == event["target"]:
        sys.exit(f"{event['id']}: actor and target must differ")
    if event["type"] == "score_change" and event["before"] == event["after"]:
        sys.exit(f"{event['id']}: score did not change")

for state in clip["states"]:
    start, end = state["start"], state["end"]
    if not start < end <= duration:
        sys.exit(f"{state['id']}: invalid state interval")
    if (state.get("active_before_clip") and start != 0) or (state.get("open_at_end") and end != duration):
        sys.exit(f"{state['id']}: state does not touch the marked clip boundary")
    previous = start
    for change in state.get("changes", []):
        if not previous <= change["t"] < end:
            sys.exit(f"{state['id']}: change out of order or outside state")
        previous = change["t"]

for rows, time_key in ((clip["events"], "t"), (clip["states"], "start")):
    for row in rows:
        key = row["id"]
        if key in anchors or row["source"] not in sources:
            sys.exit(f"{key}: duplicate ID or unknown source")
        for role in ("actor", "target"):
            if role in row and row[role] not in players:
                sys.exit(f"{key}: unknown {role}")
        anchors[key] = row[time_key], row

for link in clip.get("links", []):
    if link["from"] == link["to"] or any(link[k] not in anchors for k in ("from", "to", "via") if k in link):
        sys.exit(f"Invalid link from {link['from']} to {link['to']}")

lines = [f"{clip['player']} · {context.get('zone', clip['game'])} · {duration:.2f}s"]
if match:
    totals = [match["result"]] if "result" in match else []
    for key in ("killing_blows", "deaths"):
        if key in match:
            label = key.replace("_", " ")
            totals.append(f"{match[key]} {label.removesuffix('s') if match[key] == 1 else label}")
    lines.append(f"Whole match [{match['source']}]  " + " · ".join(totals))
for play in clip.get("plays", []):
    start, end = play["start"], play["end"]
    if not start < end <= duration:
        sys.exit("Invalid play interval")
    lines.append(f"{start:.2f}–{end:.2f}s  {play['title']}  ({play['by']})")
    previous = start
    for beat in play["beats"]:
        key = beat["anchor"]
        if key not in anchors:
            sys.exit(f"Unknown anchor {key}")
        t, row = anchors[key]
        if not previous <= t < end:
            sys.exit(f"{key}: beat out of order or outside play")
        prior = f" Started {row['prior_seconds']:.2f}s before the clip." if "prior_seconds" in row else ""
        lines.append(f"  {t:6.2f}s  {beat['text']}{prior}  [{row['source']}]")
        previous = t
if not clip.get("plays"):
    lines.append(f"{len(clip['events'])} events · {len(clip['states'])} states · no suggested plays")
print("\n".join(lines))
