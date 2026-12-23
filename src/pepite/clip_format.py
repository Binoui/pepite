import heapq
from collections.abc import Iterator
from operator import itemgetter
from sys import float_info

OUTCOMES = {"killing_blow", "death", "duel_win", "flag_capture", "score_change"}
SUMMARY_LIMIT = 12


def _time(value: float) -> float:
    if type(value) not in (int, float) or not 0 <= value <= float_info.max:
        raise ValueError("Invalid time")
    return value


def index(clip: dict) -> dict[str, tuple[float, dict]]:
    duration = _time(clip["media"]["duration"])
    if duration == 0:
        raise ValueError("Empty clip")
    context = clip["context"]
    players = context["players"]
    sources = clip["sources"]
    match = context.get("match")
    if clip["player"] not in players or context.get("opponent", clip["player"]) not in players:
        raise ValueError("Unknown player or opponent")
    for fact in context.get("items", []) + ([match] if match else []):
        if fact["source"] not in sources:
            raise ValueError(f"Unknown context source {fact['source']}")

    anchors = {}
    previous = 0
    for event in clip["events"]:
        if not previous <= _time(event["t"]) < duration:
            raise ValueError(f"{event['id']}: event out of order or outside clip")
        previous = event["t"]
        if event["type"] in ("duel_win", "killing_blow") and event["actor"] == event["target"]:
            raise ValueError(f"{event['id']}: actor and target must differ")
        if event["type"] == "score_change" and event["before"] == event["after"]:
            raise ValueError(f"{event['id']}: score did not change")

    for state in clip["states"]:
        start, end = _time(state["start"]), _time(state["end"])
        if not start < end <= duration:
            raise ValueError(f"{state['id']}: invalid state interval")
        if (state.get("active_before_clip") and start != 0) or (state.get("open_at_end") and end != duration):
            raise ValueError(f"{state['id']}: state does not touch the marked clip boundary")
        if "prior_seconds" in state and (not state.get("active_before_clip") or not _time(state["prior_seconds"])):
            raise ValueError(f"{state['id']}: invalid prior time")
        previous = start
        for change in state.get("changes", []):
            if not previous <= _time(change["t"]) < end:
                raise ValueError(f"{state['id']}: change out of order or outside state")
            previous = change["t"]

    for rows, time_key in ((clip["events"], "t"), (clip["states"], "start")):
        for row in rows:
            key = row["id"]
            if key in anchors or row["source"] not in sources:
                raise ValueError(f"{key}: duplicate ID or unknown source")
            for role in ("actor", "target"):
                if role in row and row[role] not in players:
                    raise ValueError(f"{key}: unknown {role}")
            anchors[key] = row[time_key], row

    for link in clip.get("links", []):
        if link["from"] == link["to"] or any(link[k] not in anchors for k in ("from", "to", "via") if k in link):
            raise ValueError(f"Invalid link from {link['from']} to {link['to']}")

    for play in clip.get("plays", []):
        start, end = _time(play["start"]), _time(play["end"])
        if not start < end <= duration:
            raise ValueError("Invalid play interval")
        previous = start
        for beat in play["beats"]:
            key = beat["anchor"]
            if key not in anchors:
                raise ValueError(f"Unknown anchor {key}")
            t, _ = anchors[key]
            if not previous <= t < end:
                raise ValueError(f"{key}: beat out of order or outside play")
            previous = t
    return anchors


def heading(clip: dict) -> list[str]:
    duration = clip["media"]["duration"]
    context = clip["context"]
    match = context.get("match")
    lines = [f"{clip['player']} · {context.get('zone', clip['game'])} · {duration:.2f}s"]
    if match:
        totals = [match["result"]] if "result" in match else []
        for key in ("killing_blows", "deaths"):
            if key in match:
                label = key.replace("_", " ")
                totals.append(f"{match[key]} {label.removesuffix('s') if match[key] == 1 else label}")
        lines.append(f"Whole match [{match['source']}]  " + " · ".join(totals))
    return lines


def describe(row: dict, items: dict[int, str]) -> str | None:
    actor = row.get("actor", "")
    target = row.get("target", "")
    spell = row.get("spell", "")
    match row["type"]:
        case "flag_carry":
            text = f"{actor} carries the {row['flag']} flag"
            if row.get("active_before_clip"):
                prior = row.get("prior_seconds")
                text += f" (started {prior:.2f}s before the clip)" if prior else " (already held)"
            text += " through the cut" if row.get("open_at_end") else f" until {row['end']:.2f}s"
        case "duel_win":
            text = f"{actor} wins the duel against {target}"
        case "flag_capture":
            text = f"{actor} captures the {row['flag']} flag"
        case "score_change":
            text = f"{row['team']} score changes from {row['before']} to {row['after']}"
        case "tag":
            text = "Player tag"
        case "killing_blow":
            text = f"{actor} kills {target}"
        case "death":
            text = f"{target} dies"
        case "interrupt":
            text = f"{actor} interrupts {target} ({row.get('interrupted', spell)})"
        case "missed" if row.get("reason") == "REFLECT":
            text = f"{target} reflects {actor}'s {spell}"
        case "aura_broken_spell" if "broken_by" in row:
            text = f"{row['broken_by']} breaks {spell} on {target}"
        case "cast_success" if row.get("spell_id") in items:
            item = items[row["spell_id"]]
            text = f"{actor} uses {item}"
            if spell and spell != item:
                text += f" ({spell})"
        case "damage" | "periodic_damage" if row.get("target_hp") == 1 and "amount" in row:
            text = f"{spell} hits {target} for {row['amount']}. {target} has 1 HP."
        case _:
            return None
    return text


def facts(clip: dict, anchors: dict, start: float, end: float) -> Iterator[tuple[str, str]]:
    items = {item["spell_id"]: item["name"] for item in clip["context"].get("items", [])}
    for t, row in sorted(anchors.values(), key=itemgetter(0)):
        if t >= end:
            break
        if row["type"] == "flag_carry":
            if row["end"] <= start:
                continue
            if t < start:
                row = dict(row, active_before_clip=True, prior_seconds=None)
                t = start
            if row["end"] > end:
                row = dict(row, open_at_end=True)
        if t >= start and (text := describe(row, items)):
            yield row["type"], f"  {t:6.2f}s  {text}  [{row['source']}]"


def summary(clip: dict, anchors: dict, start: float, end: float) -> list[str]:
    selected = []
    omitted = 0
    for i, (kind, line) in enumerate(facts(clip, anchors, start, end)):
        priority = (kind in OUTCOMES, i < 4)
        heapq.heappush(selected, (priority, i, line))
        if len(selected) > SUMMARY_LIMIT:
            heapq.heappop(selected)
            omitted += 1
    lines = heading(clip)
    lines.extend(line.lstrip() for _, _, line in sorted(selected, key=itemgetter(1)))
    if omitted:
        lines.append(f"{omitted} more moments in the gameplay file")
    return [line if len(line) <= 160 else line[:159] + "…" for line in lines]


def read(clip: dict) -> list[str]:
    anchors = index(clip)
    lines = heading(clip)
    for play in clip.get("plays", []):
        start, end = play["start"], play["end"]
        lines.append(f"{start:.2f}–{end:.2f}s  {play['title']}  ({play['by']})")
        for beat in play["beats"]:
            key = beat["anchor"]
            t, row = anchors[key]
            prior = f" Started {row['prior_seconds']:.2f}s before the clip." if "prior_seconds" in row else ""
            lines.append(f"  {t:6.2f}s  {beat['text']}{prior}  [{row['source']}]")
    if not clip.get("plays"):
        lines.append(f"{len(clip['events'])} events · {len(clip['states'])} states")
        lines.extend(line for _, line in facts(clip, anchors, 0, clip["media"]["duration"]))
    return lines
