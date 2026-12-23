use anyhow::{Result, bail, ensure};
use serde_json::{Map, Value};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

pub const SUMMARY_LIMIT: usize = 12;

pub fn is_outcome(kind: &str) -> bool {
    matches!(kind, "killing_blow" | "death" | "duel_win" | "flag_capture" | "score_change")
}

fn valid_time(val: Option<&Value>) -> Result<f64> {
    let Some(v) = val else { bail!("Invalid time") };
    if v.is_boolean() {
        bail!("Invalid time");
    }
    let Some(t) = v.as_f64() else { bail!("Invalid time") };
    if !t.is_finite() || t < 0.0 {
        bail!("Invalid time");
    }
    Ok(t)
}

#[derive(Clone, Debug)]
pub struct Anchors {
    pub order: Vec<(String, f64, Map<String, Value>)>,
    pub by_id: HashMap<String, usize>,
}

impl Anchors {
    pub fn get(&self, id: &str) -> Option<(f64, &Map<String, Value>)> {
        let &idx = self.by_id.get(id)?;
        let (_, t, row) = &self.order[idx];
        Some((*t, row))
    }
}

pub fn index(clip: &Map<String, Value>) -> Result<Anchors> {
    let media =
        clip.get("media").and_then(Value::as_object).ok_or_else(|| anyhow::anyhow!("Missing media"))?;
    let duration = valid_time(media.get("duration"))?;
    ensure!(duration > 0.0, "Empty clip");

    let context =
        clip.get("context").and_then(Value::as_object).ok_or_else(|| anyhow::anyhow!("Missing context"))?;
    let players = context
        .get("players")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow::anyhow!("Missing players"))?;
    let sources =
        clip.get("sources").and_then(Value::as_object).ok_or_else(|| anyhow::anyhow!("Missing sources"))?;
    let player =
        clip.get("player").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("Missing player"))?;
    let opponent = context.get("opponent").and_then(Value::as_str).unwrap_or(player);
    ensure!(players.contains_key(player) && players.contains_key(opponent), "Unknown player or opponent");

    if let Some(items) = context.get("items").and_then(Value::as_array) {
        for item in items {
            let src = item
                .get("source")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("Missing item source"))?;
            ensure!(sources.contains_key(src), "Unknown context source {src}");
        }
    }
    if let Some(m) = context.get("match").and_then(Value::as_object) {
        let src =
            m.get("source").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("Missing match source"))?;
        ensure!(sources.contains_key(src), "Unknown context source {src}");
    }

    let events =
        clip.get("events").and_then(Value::as_array).ok_or_else(|| anyhow::anyhow!("Missing events"))?;
    let states =
        clip.get("states").and_then(Value::as_array).ok_or_else(|| anyhow::anyhow!("Missing states"))?;

    let mut previous = 0.0;
    for event_val in events {
        let event = event_val.as_object().ok_or_else(|| anyhow::anyhow!("Invalid event"))?;
        let id =
            event.get("id").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("Missing event id"))?;
        let t = valid_time(event.get("t"))?;
        ensure!(t >= previous && t < duration, "{id}: event out of order or outside clip");
        previous = t;
        let kind =
            event.get("type").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("Missing type"))?;
        if matches!(kind, "duel_win" | "killing_blow") {
            let actor = event.get("actor").and_then(Value::as_str);
            let target = event.get("target").and_then(Value::as_str);
            ensure!(
                actor.is_some() && target.is_some() && actor != target,
                "{id}: actor and target must differ"
            );
        }
        if kind == "score_change" {
            let before = event.get("before");
            let after = event.get("after");
            ensure!(before.is_some() && after.is_some() && before != after, "{id}: score did not change");
        }
    }

    for state_val in states {
        let state = state_val.as_object().ok_or_else(|| anyhow::anyhow!("Invalid state"))?;
        let id =
            state.get("id").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("Missing state id"))?;
        let start = valid_time(state.get("start"))?;
        let end = valid_time(state.get("end"))?;
        ensure!(start < end && end <= duration, "{id}: invalid state interval");
        let active_before = state.get("active_before_clip").and_then(Value::as_bool).unwrap_or(false);
        let open_at_end = state.get("open_at_end").and_then(Value::as_bool).unwrap_or(false);
        ensure!(
            (!active_before || start == 0.0) && (!open_at_end || end == duration),
            "{id}: state does not touch the marked clip boundary"
        );
        if let Some(prior_val) = state.get("prior_seconds") {
            let prior = valid_time(Some(prior_val))?;
            ensure!(active_before && prior > 0.0, "{id}: invalid prior time");
        }
        if let Some(changes) = state.get("changes").and_then(Value::as_array) {
            let mut prev = start;
            for ch in changes {
                let t = valid_time(ch.get("t"))?;
                ensure!(t >= prev && t < end, "{id}: change out of order or outside state");
                prev = t;
            }
        }
    }

    let mut order = Vec::with_capacity(events.len() + states.len());
    let mut by_id = HashMap::with_capacity(events.len() + states.len());
    for (rows, time_key) in [(events, "t"), (states, "start")] {
        for row_val in rows {
            let row = row_val.as_object().ok_or_else(|| anyhow::anyhow!("Invalid row"))?;
            let key = row.get("id").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("Missing id"))?;
            let src =
                row.get("source").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("Missing source"))?;
            ensure!(
                !by_id.contains_key(key) && sources.contains_key(src),
                "{key}: duplicate ID or unknown source"
            );
            for role in ["actor", "target"] {
                if let Some(v) = row.get(role) {
                    let name = v.as_str().ok_or_else(|| anyhow::anyhow!("{key}: unknown {role}"))?;
                    ensure!(players.contains_key(name), "{key}: unknown {role}");
                }
            }
            let t = valid_time(row.get(time_key))?;
            let idx = order.len();
            order.push((key.to_owned(), t, row.clone()));
            by_id.insert(key.to_owned(), idx);
        }
    }

    if let Some(links) = clip.get("links").and_then(Value::as_array) {
        for link_val in links {
            let link = link_val.as_object().ok_or_else(|| anyhow::anyhow!("Invalid link"))?;
            let from =
                link.get("from").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("Invalid link"))?;
            let to = link.get("to").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("Invalid link"))?;
            ensure!(
                from != to && by_id.contains_key(from) && by_id.contains_key(to),
                "Invalid link from {from} to {to}"
            );
            if let Some(via) = link.get("via") {
                let via_s =
                    via.as_str().ok_or_else(|| anyhow::anyhow!("Invalid link from {from} to {to}"))?;
                ensure!(by_id.contains_key(via_s), "Invalid link from {from} to {to}");
            }
        }
    }

    if let Some(plays) = clip.get("plays").and_then(Value::as_array) {
        for play_val in plays {
            let play = play_val.as_object().ok_or_else(|| anyhow::anyhow!("Invalid play"))?;
            let start = valid_time(play.get("start"))?;
            let end = valid_time(play.get("end"))?;
            ensure!(start < end && end <= duration, "Invalid play interval");
            let beats = play
                .get("beats")
                .and_then(Value::as_array)
                .ok_or_else(|| anyhow::anyhow!("Missing beats"))?;
            let mut prev = start;
            for beat in beats {
                let key = beat
                    .get("anchor")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow::anyhow!("Missing anchor"))?;
                let &idx = by_id.get(key).ok_or_else(|| anyhow::anyhow!("Unknown anchor {key}"))?;
                let t = order[idx].1;
                ensure!(t >= prev && t < end, "{key}: beat out of order or outside play");
                prev = t;
            }
        }
    }

    Ok(Anchors { order, by_id })
}

pub fn heading(clip: &Map<String, Value>) -> Vec<String> {
    let duration = clip.get("media").and_then(|v| v.get("duration")).and_then(Value::as_f64).unwrap_or(0.0);
    let context = clip.get("context").and_then(Value::as_object);
    let game = clip.get("game").and_then(Value::as_str).unwrap_or("");
    let zone = context.and_then(|c| c.get("zone")).and_then(Value::as_str).unwrap_or(game);
    let player = clip.get("player").and_then(Value::as_str).unwrap_or("");
    let mut lines = vec![format!("{player} · {zone} · {duration:.2}s")];
    if let Some(m) = context.and_then(|c| c.get("match")).and_then(Value::as_object) {
        let mut totals = Vec::new();
        if let Some(result) = m.get("result").and_then(Value::as_str) {
            totals.push(result.to_owned());
        }
        for key in ["killing_blows", "deaths"] {
            if let Some(val) = m.get(key).and_then(Value::as_i64) {
                let label = key.replace('_', " ");
                let word = if val == 1 { label.strip_suffix('s').unwrap_or(&label) } else { &label };
                totals.push(format!("{val} {word}"));
            }
        }
        let src = m.get("source").and_then(Value::as_str).unwrap_or("");
        lines.push(format!("Whole match [{src}]  {}", totals.join(" · ")));
    }
    lines
}

fn format_amount(v: &Value) -> String {
    if let Some(i) = v.as_i64() {
        i.to_string()
    } else if let Some(u) = v.as_u64() {
        u.to_string()
    } else if let Some(f) = v.as_f64() {
        if f.fract() == 0.0 && f.abs() < 1e15 { format!("{f:.1}") } else { format!("{f}") }
    } else {
        v.to_string()
    }
}

pub fn describe(row: &Map<String, Value>, items: &HashMap<i64, String>) -> Option<String> {
    let actor = row.get("actor").and_then(Value::as_str).unwrap_or("");
    let target = row.get("target").and_then(Value::as_str).unwrap_or("");
    let spell = row.get("spell").and_then(Value::as_str).unwrap_or("");
    let kind = row.get("type").and_then(Value::as_str).unwrap_or("");

    let text = match kind {
        "flag_carry" => {
            let flag = row.get("flag").and_then(Value::as_str).unwrap_or("");
            let mut s = format!("{actor} carries the {flag} flag");
            if row.get("active_before_clip").and_then(Value::as_bool) == Some(true) {
                if let Some(prior) = row.get("prior_seconds").and_then(Value::as_f64).filter(|&p| p != 0.0) {
                    s.push_str(&format!(" (started {prior:.2}s before the clip)"));
                } else {
                    s.push_str(" (already held)");
                }
            }
            if row.get("open_at_end").and_then(Value::as_bool) == Some(true) {
                s.push_str(" through the cut");
            } else {
                let end = row.get("end").and_then(Value::as_f64).unwrap_or(0.0);
                s.push_str(&format!(" until {end:.2}s"));
            }
            s
        }
        "duel_win" => format!("{actor} wins the duel against {target}"),
        "flag_capture" => {
            let flag = row.get("flag").and_then(Value::as_str).unwrap_or("");
            format!("{actor} captures the {flag} flag")
        }
        "score_change" => {
            let team = row.get("team").and_then(Value::as_str).unwrap_or("");
            let before = row.get("before").and_then(Value::as_i64).unwrap_or(0);
            let after = row.get("after").and_then(Value::as_i64).unwrap_or(0);
            format!("{team} score changes from {before} to {after}")
        }
        "tag" => "Player tag".to_owned(),
        "killing_blow" => format!("{actor} kills {target}"),
        "death" => format!("{target} dies"),
        "interrupt" => {
            let interrupted = row.get("interrupted").and_then(Value::as_str).unwrap_or(spell);
            format!("{actor} interrupts {target} ({interrupted})")
        }
        "missed" if row.get("reason").and_then(Value::as_str) == Some("REFLECT") => {
            format!("{target} reflects {actor}'s {spell}")
        }
        "aura_broken_spell" if row.contains_key("broken_by") => {
            let broken_by = row.get("broken_by").and_then(Value::as_str).unwrap_or("");
            format!("{broken_by} breaks {spell} on {target}")
        }
        "cast_success" => {
            let sid = row.get("spell_id").and_then(Value::as_i64)?;
            let item = items.get(&sid)?;
            let mut s = format!("{actor} uses {item}");
            if !spell.is_empty() && spell != item {
                s.push_str(&format!(" ({spell})"));
            }
            s
        }
        "damage" | "periodic_damage"
            if row.get("target_hp").and_then(Value::as_i64) == Some(1) && row.contains_key("amount") =>
        {
            let amt = format_amount(&row["amount"]);
            format!("{spell} hits {target} for {amt}. {target} has 1 HP.")
        }
        _ => return None,
    };
    Some(text)
}

pub fn facts(clip: &Map<String, Value>, anchors: &Anchors, start: f64, end: f64) -> Vec<(String, String)> {
    let mut items = HashMap::new();
    if let Some(arr) = clip.get("context").and_then(|v| v.get("items")).and_then(Value::as_array) {
        for item in arr {
            if let (Some(sid), Some(name)) =
                (item.get("spell_id").and_then(Value::as_i64), item.get("name").and_then(Value::as_str))
            {
                items.insert(sid, name.to_owned());
            }
        }
    }

    let mut ordered: Vec<(f64, usize)> =
        anchors.order.iter().enumerate().map(|(i, (_, t, _))| (*t, i)).collect();
    ordered.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));

    let mut out = Vec::new();
    for (mut t, idx) in ordered {
        if t >= end {
            break;
        }
        let orig = &anchors.order[idx].2;
        let kind = orig.get("type").and_then(Value::as_str).unwrap_or("");
        let mut owned_row;
        let row = if kind == "flag_carry" {
            let row_end = orig.get("end").and_then(Value::as_f64).unwrap_or(0.0);
            if row_end <= start {
                continue;
            }
            owned_row = orig.clone();
            if t < start {
                owned_row.insert("active_before_clip".into(), Value::Bool(true));
                owned_row.insert("prior_seconds".into(), Value::Null);
                t = start;
            }
            if row_end > end {
                owned_row.insert("open_at_end".into(), Value::Bool(true));
            }
            &owned_row
        } else {
            orig
        };
        if t >= start
            && let Some(text) = describe(row, &items)
        {
            let src = row.get("source").and_then(Value::as_str).unwrap_or("");
            out.push((kind.to_owned(), format!("  {t:6.2}s  {text}  [{src}]")));
        }
    }
    out
}

pub fn summary(clip: &Map<String, Value>, anchors: &Anchors, start: f64, end: f64) -> Vec<String> {
    let mut selected: BinaryHeap<Reverse<((bool, bool), usize, String)>> = BinaryHeap::new();
    let mut omitted = 0usize;
    for (i, (kind, line)) in facts(clip, anchors, start, end).into_iter().enumerate() {
        let priority = (is_outcome(&kind), i < 4);
        selected.push(Reverse((priority, i, line)));
        if selected.len() > SUMMARY_LIMIT {
            selected.pop();
            omitted += 1;
        }
    }
    let mut kept: Vec<(usize, String)> =
        selected.into_iter().map(|Reverse((_, i, line))| (i, line)).collect();
    kept.sort_by_key(|(i, _)| *i);

    let mut lines = heading(clip);
    lines.extend(kept.into_iter().map(|(_, line)| line.trim_start().to_owned()));
    if omitted > 0 {
        lines.push(format!("{omitted} more moments in the gameplay file"));
    }
    lines
        .into_iter()
        .map(|line| {
            if line.chars().count() <= 160 {
                line
            } else {
                let mut truncated: String = line.chars().take(159).collect();
                truncated.push('…');
                truncated
            }
        })
        .collect()
}

pub fn read(clip: &Map<String, Value>) -> Result<Vec<String>> {
    let anchors = index(clip)?;
    let mut lines = heading(clip);
    let plays = clip.get("plays").and_then(Value::as_array);
    let has_plays = plays.is_some_and(|p| !p.is_empty());
    if let Some(plays) = plays {
        for play_val in plays {
            let play = play_val.as_object().ok_or_else(|| anyhow::anyhow!("Invalid play"))?;
            let start = play.get("start").and_then(Value::as_f64).unwrap_or(0.0);
            let end = play.get("end").and_then(Value::as_f64).unwrap_or(0.0);
            let title = play.get("title").and_then(Value::as_str).unwrap_or("");
            let by = play.get("by").and_then(Value::as_str).unwrap_or("");
            lines.push(format!("{start:.2}–{end:.2}s  {title}  ({by})"));
            if let Some(beats) = play.get("beats").and_then(Value::as_array) {
                for beat in beats {
                    let key = beat.get("anchor").and_then(Value::as_str).unwrap_or("");
                    let text = beat.get("text").and_then(Value::as_str).unwrap_or("");
                    if let Some((t, row)) = anchors.get(key) {
                        let prior = row
                            .get("prior_seconds")
                            .and_then(Value::as_f64)
                            .map(|p| format!(" Started {p:.2}s before the clip."))
                            .unwrap_or_default();
                        let src = row.get("source").and_then(Value::as_str).unwrap_or("");
                        lines.push(format!("  {t:6.2}s  {text}{prior}  [{src}]"));
                    }
                }
            }
        }
    }
    if !has_plays {
        let ev_len = clip.get("events").and_then(Value::as_array).map_or(0, Vec::len);
        let st_len = clip.get("states").and_then(Value::as_array).map_or(0, Vec::len);
        let dur = clip.get("media").and_then(|v| v.get("duration")).and_then(Value::as_f64).unwrap_or(0.0);
        lines.push(format!("{ev_len} events · {st_len} states"));
        lines.extend(facts(clip, &anchors, 0.0, dur).into_iter().map(|(_, line)| line));
    }
    Ok(lines)
}
