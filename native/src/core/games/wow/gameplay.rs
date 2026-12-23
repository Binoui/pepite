use crate::core::{clock::Clock, time_util::round_n};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

pub fn flag_team(spell_id: i64) -> Option<&'static str> {
    match spell_id {
        301091 => Some("Alliance"),
        301089 => Some("Horde"),
        _ => None,
    }
}

pub fn item_for_spell(spell_id: i64) -> Option<(i64, &'static str)> {
    match spell_id {
        5024 => Some((4984, "Skull of Impending Doom")),
        23097 => Some((18638, "Hyper-Radiant Flame Reflector")),
        13141 => Some((10724, "Gnomish Rocket Boots")),
        _ => None,
    }
}

pub fn valid_label(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().all(|c| !c.is_control())
        && !s.starts_with("Player-")
        && !s.starts_with("Creature-")
        && !s.starts_with("Pet-")
        && !s.starts_with("GameObject-")
        && !s.starts_with('/')
        && !s.starts_with('\\')
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub at: f64,
    pub line: usize,
    pub player: String,
    pub kind: String,
    pub actor: Option<String>,
    pub target: Option<String>,
    pub spell_id: Option<i64>,
    pub spell: Option<String>,
    pub fields: Map<String, Value>,
}

#[derive(Clone, Debug, Default)]
pub struct Evidence {
    pub events: Vec<Fact>,
    pub auras: Vec<Fact>,
}

/// Standard CSV line splitter (double-quote aware, matching Python's `csv.reader([line])`).
pub fn split_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' && cur.is_empty() {
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

fn is_aura(ev: &str) -> bool {
    matches!(
        ev,
        "SPELL_AURA_APPLIED"
            | "SPELL_AURA_REMOVED"
            | "SPELL_AURA_REFRESH"
            | "SPELL_AURA_APPLIED_DOSE"
            | "SPELL_AURA_REMOVED_DOSE"
    )
}

fn is_damage(ev: &str) -> bool {
    matches!(
        ev,
        "SPELL_DAMAGE"
            | "SPELL_PERIODIC_DAMAGE"
            | "SWING_DAMAGE"
            | "SWING_DAMAGE_LANDED"
            | "RANGE_DAMAGE"
            | "ENVIRONMENTAL_DAMAGE"
            | "DAMAGE_SHIELD"
            | "DAMAGE_SPLIT"
    )
}

fn is_heal(ev: &str) -> bool {
    matches!(ev, "SPELL_HEAL" | "SPELL_PERIODIC_HEAL")
}

fn is_power(ev: &str) -> bool {
    matches!(ev, "SPELL_ENERGIZE" | "SPELL_PERIODIC_ENERGIZE" | "SPELL_DRAIN" | "SPELL_PERIODIC_DRAIN")
}

fn is_miss(ev: &str) -> bool {
    matches!(
        ev,
        "SPELL_MISSED" | "SPELL_PERIODIC_MISSED" | "RANGE_MISSED" | "SWING_MISSED" | "DAMAGE_SHIELD_MISSED"
    )
}

fn extra_spell_key(ev: &str) -> Option<&'static str> {
    match ev {
        "SPELL_INTERRUPT" => Some("interrupted"),
        "SPELL_AURA_BROKEN_SPELL" => Some("broken_by"),
        "SPELL_DISPEL" => Some("dispelled"),
        _ => None,
    }
}

fn event_kind(ev: &str) -> Option<String> {
    let supported = is_aura(ev)
        || is_damage(ev)
        || is_heal(ev)
        || is_power(ev)
        || is_miss(ev)
        || extra_spell_key(ev).is_some()
        || matches!(
            ev,
            "SPELL_CAST_START"
                | "SPELL_CAST_SUCCESS"
                | "SPELL_CAST_FAILED"
                | "SPELL_AURA_BROKEN"
                | "SPELL_ABSORBED"
                | "UNIT_DIED"
                | "PARTY_KILL"
        );
    supported.then(|| ev.strip_prefix("SPELL_").unwrap_or(ev).to_ascii_lowercase())
}

fn parse_impact(row: &[String], fields: &mut Map<String, Value>, advanced: bool) -> Option<()> {
    let kind = row.first()?.as_str();
    let mut i = if kind.starts_with("SWING_") || kind == "ENVIRONMENTAL_DAMAGE" { 9 } else { 12 };
    if row.len() >= i + 19 {
        let side = if kind == "SPELL_CAST_SUCCESS" { "actor" } else { "target" };
        let guid_idx = if side == "actor" { 1 } else { 5 };
        if advanced && row[i] == row[guid_idx] && row[i] != "0000000000000000" {
            fields.insert(format!("{side}_hp"), json!(row[i + 2].parse::<i64>().ok()?));
            fields.insert(format!("{side}_max_hp"), json!(row[i + 3].parse::<i64>().ok()?));
            if row[i + 10] == "0" {
                fields.insert(format!("{side}_mana"), json!(row[i + 11].parse::<i64>().ok()?));
                fields.insert(format!("{side}_max_mana"), json!(row[i + 12].parse::<i64>().ok()?));
            }
        }
        if !advanced && kind != "SPELL_CAST_SUCCESS" {
            return None;
        }
        i += 19;
    }
    if kind == "SPELL_CAST_SUCCESS" {
        return Some(());
    }
    if kind == "ENVIRONMENTAL_DAMAGE" {
        fields.insert("environment".into(), json!(row.get(i)?.clone()));
        i += 1;
    }
    if is_power(kind) {
        let amount: f64 = row.get(i)?.parse().ok()?;
        if !amount.is_finite() || amount < 0.0 {
            return None;
        }
        let resource_id: i64 = row.get(i + 2)?.parse().ok()?;
        fields.insert("amount".into(), json!(amount));
        fields.insert("resource_id".into(), json!(resource_id));
        return Some(());
    }
    let amount: i64 = row.get(i)?.parse().ok()?;
    if amount < 0 {
        return None;
    }
    fields.insert("amount".into(), json!(amount));
    if is_heal(kind) {
        fields.insert("overheal".into(), json!(row.get(i + 2)?.parse::<i64>().ok()?));
        fields.insert("critical".into(), json!(row.get(i + 4)? == "1"));
    } else {
        fields.insert("critical".into(), json!(row.get(i + 7)? == "1"));
        let absorbed: i64 = row.get(i + 6)?.parse().ok()?;
        if absorbed != 0 {
            fields.insert("absorbed".into(), json!(absorbed));
        }
        let overkill: i64 = row.get(i + 2)?.parse().ok()?;
        if overkill >= 0 {
            fields.insert("overkill".into(), json!(overkill));
        }
    }
    Some(())
}

#[derive(Default)]
pub struct Track {
    pub evidence: Evidence,
    active: HashMap<(String, String, i64), usize>, // key -> index in evidence.auras
    player_guid: String,
    pub advanced: bool,
}

impl Track {
    pub fn close(&mut self, at: f64) {
        for idx in self.active.values().copied() {
            if let Some(fact) = self.evidence.auras.get_mut(idx) {
                fact.fields.insert("end".into(), json!(at));
            }
        }
        self.active.clear();
    }

    fn clean_name(guid: &str, name: &str) -> Result<Option<String>, ()> {
        if name.is_empty() || name == "nil" || guid == "0000000000000000" {
            return Ok(None);
        }
        let cleaned = if guid.starts_with("Player-") { name.split('-').next().unwrap_or(name) } else { name };
        if !valid_label(cleaned) {
            return Err(());
        }
        Ok(Some(cleaned.to_owned()))
    }

    fn handle_aura(&mut self, row: &[String], mut fact: Fact) {
        let event = row[0].as_str();
        let mut caster = row[1].clone();
        let recipient = row[5].clone();
        let Some(spell_id) = fact.spell_id else { return };
        if flag_team(spell_id).is_some() {
            if fact.target.as_deref() != Some(fact.player.as_str()) {
                return;
            }
            caster.clear();
            fact.kind = "flag_carry".into();
            fact.actor = Some(fact.player.clone());
            fact.target = None;
        }
        let key = (caster, recipient, spell_id);
        if matches!(event, "SPELL_AURA_APPLIED" | "SPELL_AURA_REMOVED") {
            if let Some(old_idx) = self.active.remove(&key)
                && let Some(old) = self.evidence.auras.get_mut(old_idx)
            {
                old.fields.insert("end".into(), json!(fact.at));
            }
            if event == "SPELL_AURA_APPLIED" {
                let idx = self.evidence.auras.len();
                self.evidence.auras.push(fact);
                self.active.insert(key, idx);
            }
        } else if let Some(&idx) = self.active.get(&key) {
            let stacks = if event.ends_with("_DOSE") {
                match row.get(13).and_then(|s| s.parse::<i64>().ok()) {
                    Some(v) if v >= 0 => Some(v),
                    _ => return,
                }
            } else {
                None
            };
            if let Some(active) = self.evidence.auras.get_mut(idx) {
                let changes =
                    active.fields.entry("changes".to_owned()).or_insert_with(|| Value::Array(Vec::new()));
                if let Some(arr) = changes.as_array_mut() {
                    arr.push(json!([fact.at, stacks]));
                }
            }
        }
    }

    pub fn feed(&mut self, at: f64, line: usize, body: &[u8], mine: bool) {
        let decoded = String::from_utf8_lossy(body);
        let row = split_csv_line(&decoded);
        let Some(event) = row.first().map(String::as_str) else { return };
        let Some(mut kind) = event_kind(event) else { return };
        if event == "SWING_DAMAGE" && self.advanced {
            return;
        }
        if row.len() < 9 {
            return;
        }
        let Ok(actor) = Self::clean_name(&row[1], &row[2]) else { return };
        let Ok(target) = Self::clean_name(&row[5], &row[6]) else { return };
        let (guid, player) = if mine { (&row[1], actor.as_deref()) } else { (&row[5], target.as_deref()) };
        let Some(player) = player.map(str::to_owned) else { return };
        if !guid.starts_with("Player-") {
            return;
        }
        if guid != &self.player_guid {
            self.close(at);
            self.player_guid = guid.clone();
        }
        let mut fields = Map::new();
        let mut spell_id = None;
        let mut spell = None;

        if event == "PARTY_KILL" {
            if !mine || !row[5].starts_with("Player-") || target.as_deref().is_none_or(|t| t == player) {
                return;
            }
            kind = "killing_blow".into();
        } else if event == "UNIT_DIED" {
            if target.as_deref() != Some(player.as_str()) || row.get(9).map(String::as_str) == Some("1") {
                return;
            }
            kind = "death".into();
            self.close(at);
        } else {
            let swing = event.starts_with("SWING_") || (event == "SPELL_ABSORBED" && row.len() == 19);
            if swing {
                spell = Some("Melee".into());
            } else if event != "ENVIRONMENTAL_DAMAGE" {
                let Ok(id) = row.get(9).map(String::as_str).unwrap_or("").parse::<i64>() else { return };
                let Some(sp) = row.get(10).map(String::as_str) else { return };
                if id <= 0 || !valid_label(sp) {
                    return;
                }
                spell_id = Some(id);
                spell = Some(sp.to_owned());
            }
            if is_aura(event) {
                let aura_kind = row.get(12).map(String::as_str).unwrap_or("");
                if matches!(aura_kind, "BUFF" | "DEBUFF") {
                    self.handle_aura(
                        &row,
                        Fact {
                            at,
                            line,
                            player,
                            kind: aura_kind.to_ascii_lowercase(),
                            actor,
                            target,
                            spell_id,
                            spell,
                            fields,
                        },
                    );
                }
                return;
            }
            if is_miss(event) || event == "SPELL_CAST_FAILED" {
                let Some(reason) = row.get(if swing { 9 } else { 12 }) else { return };
                fields.insert("reason".into(), json!(reason));
                if is_miss(event) {
                    kind = "missed".into();
                }
            } else if let Some(key) = extra_spell_key(event) {
                let Ok(extra_id) = row.get(12).map(String::as_str).unwrap_or("").parse::<i64>() else {
                    return;
                };
                let Some(extra_name) = row.get(13) else { return };
                fields.insert(key.into(), json!(extra_name));
                fields.insert(format!("{key}_id"), json!(extra_id));
            } else if event == "SPELL_ABSORBED" {
                let i = if swing { 13 } else { 16 };
                let Ok(shield_id) = row.get(i).map(String::as_str).unwrap_or("").parse::<i64>() else {
                    return;
                };
                let Some(shield) = row.get(i + 1) else { return };
                let Ok(absorbed) = row.get(i + 3).map(String::as_str).unwrap_or("").parse::<i64>() else {
                    return;
                };
                fields.insert("shield".into(), json!(shield));
                fields.insert("shield_id".into(), json!(shield_id));
                fields.insert("absorbed".into(), json!(absorbed));
            } else if is_damage(event) || is_heal(event) || is_power(event) || event == "SPELL_CAST_SUCCESS" {
                if parse_impact(&row, &mut fields, self.advanced).is_none() {
                    return;
                }
                if is_damage(event) && event != "SPELL_PERIODIC_DAMAGE" {
                    kind = "damage".into();
                }
            }

            let fields_ok = fields.values().all(|v| match v {
                Value::String(s) => valid_label(s),
                Value::Number(n) => n.as_f64().is_some_and(|x| x >= 0.0),
                Value::Bool(_) => true,
                _ => false,
            });
            if !fields_ok {
                return;
            }

            if matches!(event, "SPELL_AURA_BROKEN" | "SPELL_AURA_BROKEN_SPELL")
                && let Some(sid) = spell_id
            {
                let matching: Vec<_> =
                    self.active.keys().filter(|k| k.1 == row[5] && k.2 == sid).cloned().collect();
                if matching.len() == 1
                    && let Some(idx) = self.active.remove(&matching[0])
                    && let Some(active) = self.evidence.auras.get_mut(idx)
                {
                    active.fields.insert("end".into(), json!(at));
                }
            }
        }

        let fact = Fact { at, line, player, kind, actor, target, spell_id, spell, fields };
        let events = &mut self.evidence.events;
        if events.last().is_some_and(|last| last.at > at) {
            let pos = events.partition_point(|e| e.at <= at);
            events.insert(pos, fact);
        } else {
            events.push(fact);
        }
    }
}

pub fn records(
    evidence: &Evidence,
    prefix: &str,
    clock: &Clock,
    dur: f64,
) -> Vec<(Fact, Map<String, Value>)> {
    let base = |fact: &Fact| -> Map<String, Value> {
        let mut row = Map::new();
        row.insert("id".into(), json!(format!("{prefix}{}", fact.line)));
        row.insert("source".into(), json!("log"));
        row.insert("type".into(), json!(fact.kind));
        if let Some(a) = &fact.actor {
            row.insert("actor".into(), json!(a));
        }
        if let Some(t) = &fact.target {
            row.insert("target".into(), json!(t));
        }
        if let Some(s) = &fact.spell {
            row.insert("spell".into(), json!(s));
        }
        if let Some(sid) = fact.spell_id {
            row.insert("spell_id".into(), json!(sid));
        }
        row
    };

    let t0 = clock.wall(0.0);
    let t1 = clock.wall(dur);
    let lo = evidence.events.partition_point(|f| f.at < t0);
    let hi = lo + evidence.events[lo..].partition_point(|f| f.at < t1);
    let last_tick = ((dur * 10_000.0).ceil() - 1.0) / 10_000.0;
    let mut participants: HashSet<String> = HashSet::new();
    let mut out = Vec::new();

    for fact in &evidence.events[lo..hi] {
        if let Some(a) = &fact.actor {
            participants.insert(a.clone());
        }
        if let Some(t) = &fact.target {
            participants.insert(t.clone());
        }
        let t = round_n(clock.of_wall(fact.at), 4).min(last_tick);
        let mut row = base(fact);
        row.insert("t".into(), json!(t));
        for (k, v) in &fact.fields {
            row.insert(k.clone(), v.clone());
        }
        out.push((fact.clone(), row));
    }

    for fact in &evidence.auras {
        let until = fact.fields.get("end").and_then(Value::as_f64);
        if fact.at >= t1 || until.is_some_and(|u| u <= t0) {
            continue;
        }
        let start = round_n(clock.of_wall(fact.at), 4).max(0.0);
        let end = match until {
            Some(u) if u < t1 => round_n(clock.of_wall(u), 4).min(dur),
            _ => dur,
        };
        if end <= start {
            continue;
        }
        let mut state = base(fact);
        state.insert("start".into(), json!(start));
        state.insert("end".into(), json!(end));
        if fact.kind == "flag_carry"
            && let Some(sid) = fact.spell_id
            && let Some(flag) = flag_team(sid)
        {
            state.insert("flag".into(), json!(flag));
        }
        if fact.at < t0 {
            state.insert("active_before_clip".into(), json!(true));
            let prior = round_n(-clock.of_wall(fact.at), 4);
            if prior != 0.0 {
                state.insert("prior_seconds".into(), json!(prior));
            }
        }
        if until.is_none_or(|u| u >= t1) {
            state.insert("open_at_end".into(), json!(true));
        }
        if let Some(changes) = fact.fields.get("changes").and_then(Value::as_array) {
            let mut list = Vec::new();
            for entry in changes {
                if let Some(pair) = entry.as_array()
                    && pair.len() == 2
                    && let Some(at) = pair[0].as_f64()
                {
                    let t = round_n(clock.of_wall(at), 4);
                    if at >= t0 && t >= start && t < end {
                        let ch = match pair[1].as_i64() {
                            Some(stacks) => json!({"t": t, "stacks": stacks}),
                            None => json!({"t": t, "refresh": true}),
                        };
                        list.push(ch);
                    }
                }
            }
            if !list.is_empty() {
                state.insert("changes".into(), Value::Array(list));
            }
        }
        if fact.kind == "buff"
            && state.get("active_before_clip").and_then(Value::as_bool) == Some(true)
            && state.get("open_at_end").and_then(Value::as_bool) == Some(true)
            && !state.contains_key("changes")
        {
            if fact.target.as_deref() != Some(fact.player.as_str())
                && fact.target.as_ref().is_none_or(|t| !participants.contains(t))
            {
                continue;
            }
            if fact.actor.as_deref() != Some(fact.player.as_str())
                && fact.actor.as_ref().is_none_or(|a| !participants.contains(a))
            {
                state.remove("actor");
            }
        }
        out.push((fact.clone(), state));
    }

    out
}
