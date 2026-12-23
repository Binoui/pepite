use crate::core::{clock::Clock, time_util::round_n};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const TOTALS: &[&str] = &["killing_blows", "deaths", "honorable_kills", "damage", "healing"];
const MAX_SAVE_BYTES: usize = 4 * 1024 * 1024;

static ARRAY_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?ms)^[ \t]*PepiteEvents\s*=\s*\{(.*?)^[ \t]*\}").unwrap());
static LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*(?:\[\d+\]\s*=\s*)?"([^"\\]*)"\s*,?\s*(?:--.*)?$"#).unwrap());

#[derive(Clone, Debug, PartialEq)]
struct Record {
    id: String,
    at: f64,
    player: String,
    zone_id: Option<i64>,
    zone: String,
    fact: Map<String, Value>,
    duration: f64,
}

impl Record {
    fn overlaps(&self, dur: f64) -> bool {
        if self.duration != 0.0 {
            self.at > 0.0 && self.at - self.duration < dur
        } else {
            self.at >= 0.0 && self.at < dur && round_n(self.at, 4) < dur
        }
    }
}

fn parse_number(text: &str) -> Option<i64> {
    if !(1..=12).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn parse_name(text: &str) -> Option<String> {
    if text.is_empty() || text.chars().count() > 24 || !text.chars().all(char::is_alphabetic) {
        return None;
    }
    Some(text.to_owned())
}

fn percent_decode_strict(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn decode_record(line: &str, clock: &Clock) -> Option<Record> {
    let parts: Vec<&str> = line.split('|').collect();
    if parts.len() < 9 || parts[0] != "1" {
        return None;
    }
    let anchor = parse_number(parts[1])?;
    let run = parse_number(parts[2])?;
    let seq = parse_number(parts[3])?;
    let elapsed = parse_number(parts[4])?;
    let player = parse_name(parts[5])?;
    let zone_id = if parts[6].is_empty() { None } else { Some(parse_number(parts[6])?) };
    let decoded_zone = percent_decode_strict(parts[7])?;
    let zone = if decoded_zone.len() > 100
        || decoded_zone.trim().is_empty()
        || decoded_zone.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | '|'))
    {
        String::new()
    } else {
        decoded_zone
    };
    let kind = parts[8];
    let fields = &parts[9..];
    let uid = format!("addon-{anchor}-{run}-{seq}");
    let login_t = clock.of_wall(anchor as f64);
    let at = round_n(login_t + elapsed as f64 / 1000.0, 6);
    let mut fact = Map::new();
    fact.insert("source".into(), json!("addon"));
    let mut duration = 0.0;

    match (kind, fields) {
        ("tag", [_]) => {
            fact.insert("type".into(), json!("tag"));
            fact.insert("actor".into(), json!(player));
        }
        ("duel_win", [actor, target]) if (*actor == player || *target == player) && actor != target => {
            fact.insert("type".into(), json!("duel_win"));
            fact.insert("actor".into(), json!(parse_name(actor)?));
            fact.insert("target".into(), json!(parse_name(target)?));
        }
        ("flag_capture", [actor, flag]) if zone_id == Some(489) && matches!(*flag, "Alliance" | "Horde") => {
            fact.insert("type".into(), json!("flag_capture"));
            fact.insert("actor".into(), json!(parse_name(actor)?));
            fact.insert("flag".into(), json!(flag));
        }
        ("score_change", [team, before, after])
            if zone_id == Some(489) && matches!(*team, "Alliance" | "Horde") =>
        {
            let b = parse_number(before)?;
            let a = parse_number(after)?;
            if !(b < a && a <= 3) {
                return None;
            }
            fact.insert("type".into(), json!("score_change"));
            fact.insert("team".into(), json!(team));
            fact.insert("before".into(), json!(b));
            fact.insert("after".into(), json!(a));
        }
        ("match", [span, result, values @ ..])
            if zone_id.is_some_and(|z| z != 0)
                && matches!(*result, "win" | "loss")
                && values.len() == TOTALS.len() =>
        {
            let span_ms = parse_number(span)?;
            if !(0 < span_ms && span_ms <= elapsed) {
                return None;
            }
            duration = span_ms as f64 / 1000.0;
            fact.insert("result".into(), json!(result));
            for (key, val) in TOTALS.iter().zip(values.iter()) {
                if !val.is_empty() {
                    fact.insert((*key).into(), json!(parse_number(val)?));
                }
            }
        }
        _ => return None,
    }
    Some(Record { id: uid, at, player, zone_id, zone, fact, duration })
}

fn read_records(path: &Path, clock: &Clock) -> Vec<Record> {
    if !path.is_file() {
        return Vec::new();
    }
    let Ok(f) = fs::File::open(path) else { return Vec::new() };
    let mut raw = Vec::new();
    if f.take((MAX_SAVE_BYTES + 1) as u64).read_to_end(&mut raw).is_err() || raw.len() > MAX_SAVE_BYTES {
        return Vec::new();
    }
    let Ok(text) = std::str::from_utf8(&raw) else { return Vec::new() };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let Some(caps) = ARRAY_RE.captures(text) else { return Vec::new() };
    let mut out = Vec::new();
    for line in caps[1].lines() {
        if let Some(m) = LINE_RE.captures(line)
            && let Some(rec) = decode_record(&m[1], clock)
        {
            out.push(rec);
        }
    }
    out
}

fn saved_variable_paths(folder: &Path) -> Vec<PathBuf> {
    let accounts = folder.join("WTF/Account");
    let Ok(entries) = fs::read_dir(&accounts) else { return Vec::new() };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path().join("SavedVariables/Pepite.lua"))
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    paths
}

pub fn enrich(
    folder: &Path,
    clock: &Clock,
    dur: f64,
    data: Option<Map<String, Value>>,
) -> Option<Map<String, Value>> {
    if dur <= 0.0 {
        return data;
    }
    let data_player = data.as_ref().and_then(|d| d.get("player").and_then(Value::as_str)).map(str::to_owned);
    let zone_id =
        data.as_ref().and_then(|d| d.get("context")).and_then(|c| c.get("zone_id")).and_then(Value::as_i64);

    let mut records: HashMap<String, Record> = HashMap::new();
    for path in saved_variable_paths(folder) {
        let mut current: HashMap<String, Record> = HashMap::new();
        for rec in read_records(&path, clock) {
            if let Some(ref expected) = data_player
                && rec.player != *expected
            {
                continue;
            }
            if let (Some(z), Some(rz)) = (zone_id, rec.zone_id)
                && z != rz
            {
                continue;
            }
            if rec.overlaps(dur) {
                if let Some(existing) = current.get(&rec.id)
                    && *existing != rec
                {
                    return data;
                }
                current.insert(rec.id.clone(), rec);
            }
        }
        if !current.is_empty() {
            if !records.is_empty() && current != records {
                return data;
            }
            records = current;
        }
    }

    let players: HashSet<&str> = records.values().map(|r| r.player.as_str()).collect();
    if players.len() != 1 {
        return data;
    }
    let player = (*players.iter().next().unwrap()).to_owned();
    let matches: Vec<Record> = records.values().filter(|r| r.duration != 0.0).cloned().collect();
    if matches.len() > 1 {
        records.retain(|_, r| r.duration == 0.0);
        if records.is_empty() {
            return data;
        }
    }

    let mut doc = data.unwrap_or_else(|| {
        let mut m = Map::new();
        m.insert("player".into(), json!(player));
        m.insert("context".into(), json!({"players": {player.clone(): {}}}));
        m.insert("events".into(), Value::Array(Vec::new()));
        m.insert("states".into(), Value::Array(Vec::new()));
        m.insert("sources".into(), Value::Object(Map::new()));
        m
    });

    let zones: HashSet<(Option<i64>, &str)> =
        records.values().map(|r| (r.zone_id, r.zone.as_str())).collect();
    if zones.len() == 1 {
        let (zid, zname) = *zones.iter().next().unwrap();
        let has_duel =
            records.values().any(|r| r.fact.get("type").and_then(Value::as_str) == Some("duel_win"));
        if let Some(ctx) = doc.get_mut("context").and_then(Value::as_object_mut) {
            if let Some(id) = zid {
                ctx.entry("zone_id".to_owned()).or_insert_with(|| json!(id));
            }
            if !zname.is_empty() {
                ctx.entry("zone".to_owned()).or_insert_with(|| json!(zname));
            }
            if zid == Some(489) || matches.len() == 1 {
                ctx.entry("activity".to_owned()).or_insert_with(|| json!("battleground"));
            } else if has_duel {
                ctx.insert("activity".into(), json!("duel"));
            }
        }
    }
    if matches.len() == 1
        && let Some(ctx) = doc.get_mut("context").and_then(Value::as_object_mut)
    {
        ctx.insert("match".into(), Value::Object(matches[0].fact.clone()));
    }

    if let Some(sources) = doc.get_mut("sources").and_then(Value::as_object_mut) {
        sources.insert(
            "addon".into(),
            json!({
                "kind": "addon",
                "scope": "Player tags, duel and flag announcements, team scores and personal match totals when available.",
                "clock": "Login time plus elapsed milliseconds. Older saves can include a login clock error."
            }),
        );
    }

    let existing: HashSet<String> = doc
        .get("events")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter().filter_map(|e| e.get("id").and_then(Value::as_str).map(str::to_owned)).collect()
        })
        .unwrap_or_default();

    let mut new_players = Vec::new();
    let mut new_events = Vec::new();
    let mut sorted_records: Vec<Record> = records.into_values().collect();
    sorted_records.sort_by(|a, b| a.id.cmp(&b.id));
    for r in sorted_records {
        if r.duration != 0.0 || existing.contains(&r.id) {
            continue;
        }
        for role in ["actor", "target"] {
            if let Some(name) = r.fact.get(role).and_then(Value::as_str) {
                new_players.push(name.to_owned());
            }
        }
        let mut ev = r.fact;
        ev.insert("id".into(), json!(r.id));
        ev.insert("t".into(), json!(round_n(r.at, 4)));
        new_events.push(Value::Object(ev));
    }

    if let Some(players_map) = doc
        .get_mut("context")
        .and_then(Value::as_object_mut)
        .and_then(|c| c.get_mut("players"))
        .and_then(Value::as_object_mut)
    {
        for p in new_players {
            players_map.entry(p).or_insert_with(|| json!({}));
        }
    }
    if let Some(events) = doc.get_mut("events").and_then(Value::as_array_mut) {
        events.extend(new_events);
        events.sort_by(|a, b| {
            let ta = a.get("t").and_then(Value::as_f64).unwrap_or(0.0);
            let tb = b.get("t").and_then(Value::as_f64).unwrap_or(0.0);
            ta.total_cmp(&tb)
        });
    }
    Some(doc)
}
