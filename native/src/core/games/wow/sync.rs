use super::{
    finder::{FoundPlay, Query},
    format_moment,
    gameplay::{Evidence, Fact, flag_team, valid_label},
    parse::{Fight, Log, Moment},
    timeline::{
        BuiltTimeline, LogSource, Window, build_fights, build_gameplay, build_heat, build_location,
        build_moments,
    },
};
use crate::core::{
    clock::Clock,
    time_util::{MAX_UTC_EPOCH, MIN_UTC_EPOCH, format_utc_clock_ms},
};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const MAX_LINE: usize = 65_536;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AnchorChoice {
    pub index: usize,
    pub clock: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SyncInfo {
    pub anchor: String,
    pub video_t: f64,
    pub revision: String,
}

fn valid_utc_time(t: f64) -> bool {
    t.is_finite() && (MIN_UTC_EPOCH..MAX_UTC_EPOCH).contains(&t)
}

fn validate_event_fields(kind: &str, fields: &Map<String, Value>) -> bool {
    let required: &[&str] = match kind {
        "death" | "killing_blow" | "cast_start" | "cast_success" | "aura_broken" => &[],
        "missed" | "cast_failed" => &["reason"],
        "interrupt" => &["interrupted", "interrupted_id"],
        "aura_broken_spell" => &["broken_by", "broken_by_id"],
        "dispel" => &["dispelled", "dispelled_id"],
        "absorbed" => &["shield", "shield_id", "absorbed"],
        "damage" | "periodic_damage" => &["amount", "critical"],
        "heal" | "periodic_heal" => &["amount", "critical", "overheal"],
        "energize" | "periodic_energize" | "drain" | "periodic_drain" => &["amount", "resource_id"],
        _ => return false,
    };
    if !required.iter().all(|k| fields.contains_key(*k)) {
        return false;
    }
    let mut allowed: HashSet<&str> = required.iter().copied().collect();
    if kind == "cast_success" {
        allowed.extend(["actor_hp", "actor_max_hp", "actor_mana", "actor_max_mana"]);
    } else if required.contains(&"amount") {
        allowed.extend(["target_hp", "target_max_hp", "target_mana", "target_max_mana"]);
        if matches!(kind, "damage" | "periodic_damage") {
            allowed.extend(["overkill", "absorbed", "environment"]);
        }
    }
    for (k, v) in fields {
        if !allowed.contains(k.as_str()) {
            return false;
        }
        let ok = match k.as_str() {
            "reason" | "interrupted" | "broken_by" | "dispelled" | "shield" | "environment" => {
                v.as_str().is_some_and(valid_label)
            }
            "critical" => v.is_boolean(),
            "amount" => v.as_f64().is_some_and(|x| x.is_finite() && x >= 0.0),
            _ => v.as_i64().is_some_and(|x| x >= 0),
        };
        if !ok {
            return false;
        }
    }
    true
}

fn restore_evidence(data: &Value) -> Result<Evidence> {
    let Some(pair) = data.as_array() else { bail!("invalid evidence") };
    ensure!(pair.len() == 2, "invalid evidence");
    let Some(raw_events) = pair[0].as_array() else { bail!("invalid evidence") };
    let Some(raw_auras) = pair[1].as_array() else { bail!("invalid evidence") };
    let mut lines: HashSet<usize> = HashSet::new();

    let mut unpack = |raw: &Value| -> Result<Fact> {
        let Some(arr) = raw.as_array() else { bail!("invalid fact") };
        ensure!(arr.len() == 9, "invalid fact");
        let at = arr[0].as_f64().filter(|&t| valid_utc_time(t)).ok_or_else(|| anyhow::anyhow!("bad time"))?;
        let line = arr[1].as_u64().filter(|&n| n > 0).ok_or_else(|| anyhow::anyhow!("bad line"))? as usize;
        ensure!(lines.insert(line), "duplicate line");
        let player = arr[2]
            .as_str()
            .filter(|s| valid_label(s))
            .ok_or_else(|| anyhow::anyhow!("bad player"))?
            .to_owned();
        let kind = arr[3].as_str().ok_or_else(|| anyhow::anyhow!("bad kind"))?.to_owned();
        let opt_label = |v: &Value| -> Result<Option<String>> {
            if v.is_null() {
                Ok(None)
            } else {
                let s = v.as_str().filter(|s| valid_label(s)).ok_or_else(|| anyhow::anyhow!("bad label"))?;
                Ok(Some(s.to_owned()))
            }
        };
        let actor = opt_label(&arr[4])?;
        let target = opt_label(&arr[5])?;
        let spell = opt_label(&arr[7])?;
        let spell_id = if arr[6].is_null() {
            None
        } else {
            let sid = arr[6].as_i64().filter(|&id| id > 0).ok_or_else(|| anyhow::anyhow!("bad spell_id"))?;
            ensure!(spell.is_some(), "missing spell for spell_id");
            Some(sid)
        };
        ensure!(
            actor.as_deref() == Some(player.as_str()) || target.as_deref() == Some(player.as_str()),
            "player missing"
        );
        let fields = arr[8].as_object().cloned().ok_or_else(|| anyhow::anyhow!("bad fields"))?;
        Ok(Fact { at, line, player, kind, actor, target, spell_id, spell, fields })
    };

    let mut result = Evidence::default();
    for raw in raw_events {
        let event = unpack(raw)?;
        ensure!(validate_event_fields(&event.kind, &event.fields), "invalid event fields");
        if let Some(prev) = result.events.last() {
            ensure!((event.at, event.line) > (prev.at, prev.line), "events out of order");
        }
        match event.kind.as_str() {
            "killing_blow" => {
                ensure!(
                    event.actor.as_deref() == Some(event.player.as_str())
                        && event.target.as_deref().is_some_and(|t| t != event.player),
                    "bad killing blow"
                );
            }
            "death" => ensure!(event.target.as_deref() == Some(event.player.as_str()), "bad death"),
            _ if event.spell_id.is_none() => {
                let melee = event.spell.as_deref() == Some("Melee")
                    && matches!(event.kind.as_str(), "damage" | "missed" | "absorbed");
                let env = event.fields.contains_key("environment");
                ensure!(melee || env, "missing spell_id");
            }
            _ => {}
        }
        result.events.push(event);
    }

    for raw in raw_auras {
        let aura = unpack(raw)?;
        ensure!(matches!(aura.kind.as_str(), "buff" | "debuff" | "flag_carry"), "bad aura kind");
        let sid = aura.spell_id.ok_or_else(|| anyhow::anyhow!("aura missing spell_id"))?;
        if aura.kind == "flag_carry" {
            ensure!(
                flag_team(sid).is_some() && aura.actor.as_deref() == Some(aura.player.as_str()),
                "bad flag_carry"
            );
        }
        for k in aura.fields.keys() {
            ensure!(matches!(k.as_str(), "end" | "changes"), "extra aura field");
        }
        let end = match aura.fields.get("end") {
            Some(v) => {
                let e = v
                    .as_f64()
                    .filter(|&t| valid_utc_time(t) && t >= aura.at)
                    .ok_or_else(|| anyhow::anyhow!("bad end"))?;
                e
            }
            None => MAX_UTC_EPOCH,
        };
        if let Some(changes) = aura.fields.get("changes") {
            let arr = changes.as_array().ok_or_else(|| anyhow::anyhow!("bad changes"))?;
            let mut prev = aura.at;
            for item in arr {
                let pair =
                    item.as_array().filter(|p| p.len() == 2).ok_or_else(|| anyhow::anyhow!("bad change"))?;
                let t = pair[0]
                    .as_f64()
                    .filter(|&t| valid_utc_time(t) && t >= prev && t <= end)
                    .ok_or_else(|| anyhow::anyhow!("bad change time"))?;
                let stacks_ok = pair[1].is_null() || pair[1].as_i64().is_some_and(|s| s >= 0);
                ensure!(stacks_ok, "bad stacks");
                prev = t;
            }
        }
        result.auras.push(aura);
    }
    Ok(result)
}

fn encode_fact(f: &Fact) -> Value {
    json!([f.at, f.line, f.player, f.kind, f.actor, f.target, f.spell_id, f.spell, f.fields])
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub moments: Vec<Moment>,
    pub crits: Vec<(f64, i64, String)>,
    pub zones: Vec<(f64, String, String)>,
    pub breaks: Vec<(f64, f64)>,
    pub fights: Vec<Fight>,
    pub last_at: f64,
    pub out: HashMap<i64, i64>,
    pub inc: HashMap<i64, i64>,
    pub evidence: Option<Evidence>,
}

impl LogSource for Snapshot {
    fn moments(&self) -> &[Moment] {
        &self.moments
    }
    fn crits(&self) -> &[(f64, i64, String)] {
        &self.crits
    }
    fn zones(&self) -> &[(f64, String, String)] {
        &self.zones
    }
    fn breaks(&self) -> &[(f64, f64)] {
        &self.breaks
    }
    fn fights(&self) -> &[Fight] {
        &self.fights
    }
    fn last_at(&self) -> f64 {
        self.last_at
    }
    fn out_heat(&self) -> &HashMap<i64, i64> {
        &self.out
    }
    fn inc_heat(&self) -> &HashMap<i64, i64> {
        &self.inc
    }
    fn evidence_opt(&self) -> Option<&Evidence> {
        self.evidence.as_ref()
    }
    fn file_name(&self) -> Option<&str> {
        None
    }
}

impl Snapshot {
    pub fn parse_bytes(raw: &[u8]) -> Result<Self> {
        let mut log = Log::new(None);
        for line in raw.split_inclusive(|&b| b == b'\n') {
            if line.len() > MAX_LINE {
                bail!("This line is too long for a WoW combat log.");
            }
            log.feed(line);
        }
        for fi in &log.fights {
            if fi.ok == Some(true)
                && let Some(end) = fi.end
            {
                log.moments.push(Moment {
                    at: end,
                    kind: "boss".into(),
                    who: Some(fi.boss.clone()),
                    spell: None,
                });
            }
        }
        if log.moments.is_empty() {
            bail!("No matching events found. Choose a WoW combat log with kills, deaths or interrupts.");
        }
        log.moments.sort_by(|a, b| a.at.total_cmp(&b.at));
        let evidence = log.evidence().clone();
        Ok(Self {
            moments: log.moments,
            crits: log.crits,
            zones: log.zones,
            breaks: log.breaks,
            fights: log.fights,
            last_at: log.last_at,
            out: log.out,
            inc: log.inc,
            evidence: Some(evidence),
        })
    }

    pub fn to_json(&self) -> Value {
        let moments: Vec<Value> = self
            .moments
            .iter()
            .map(|m| {
                let mut obj = Map::new();
                obj.insert("at".into(), json!(m.at));
                obj.insert("kind".into(), json!(m.kind));
                if let Some(who) = &m.who {
                    obj.insert("who".into(), json!(who));
                }
                if let Some(spell) = &m.spell {
                    obj.insert("spell".into(), json!(spell));
                }
                Value::Object(obj)
            })
            .collect();
        let fights: Vec<Value> = self.fights.iter().map(|f| json!([f.start, f.end, f.boss, f.ok])).collect();
        let out_map: Map<String, Value> = self.out.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        let inc_map: Map<String, Value> = self.inc.iter().map(|(k, v)| (k.to_string(), json!(v))).collect();
        let evidence = self.evidence.as_ref().map(|e| {
            json!([
                e.events.iter().map(encode_fact).collect::<Vec<_>>(),
                e.auras.iter().map(encode_fact).collect::<Vec<_>>(),
            ])
        });
        json!({
            "moments": moments,
            "crits": self.crits,
            "zones": self.zones,
            "breaks": self.breaks,
            "fights": fights,
            "last_at": self.last_at,
            "out": out_map,
            "inc": inc_map,
            "evidence": evidence,
        })
    }

    pub fn restore(data: &Value) -> Result<Self> {
        let obj = data.as_object().ok_or_else(|| anyhow::anyhow!("bad snapshot"))?;
        let parse_series = |key: &str| -> Result<HashMap<i64, i64>> {
            let map = obj.get(key).and_then(Value::as_object).ok_or_else(|| anyhow::anyhow!("bad series"))?;
            let mut out = HashMap::new();
            for (k, v) in map {
                let sec: i64 = k.parse()?;
                ensure!(valid_utc_time(sec as f64), "bad series time");
                let amt = v.as_i64().filter(|&n| n >= 0).ok_or_else(|| anyhow::anyhow!("bad amount"))?;
                out.insert(sec, amt);
            }
            Ok(out)
        };

        let mut moments = Vec::new();
        for item in
            obj.get("moments").and_then(Value::as_array).ok_or_else(|| anyhow::anyhow!("bad moments"))?
        {
            let m = item.as_object().ok_or_else(|| anyhow::anyhow!("bad moment"))?;
            let at = m
                .get("at")
                .and_then(Value::as_f64)
                .filter(|&t| valid_utc_time(t))
                .ok_or_else(|| anyhow::anyhow!("bad moment time"))?;
            let kind =
                m.get("kind").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("bad moment kind"))?;
            let (who, spell) = match kind {
                "kill" | "hk" | "mob" | "boss" => {
                    ensure!(m.len() == 3, "bad moment fields");
                    let w =
                        m.get("who").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("missing who"))?;
                    (Some(w.to_owned()), None)
                }
                "interrupt" => {
                    ensure!(m.len() == 4, "bad moment fields");
                    let w =
                        m.get("who").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("missing who"))?;
                    let sp = m
                        .get("spell")
                        .and_then(Value::as_str)
                        .ok_or_else(|| anyhow::anyhow!("missing spell"))?;
                    (Some(w.to_owned()), Some(sp.to_owned()))
                }
                "death" => {
                    ensure!(m.len() == 2, "bad moment fields");
                    (None, None)
                }
                _ => bail!("unknown moment kind"),
            };
            moments.push(Moment { at, kind: kind.to_owned(), who, spell });
        }

        let last_at = obj
            .get("last_at")
            .and_then(Value::as_f64)
            .filter(|&t| valid_utc_time(t))
            .ok_or_else(|| anyhow::anyhow!("bad last_at"))?;

        let mut crits = Vec::new();
        for item in obj.get("crits").and_then(Value::as_array).ok_or_else(|| anyhow::anyhow!("bad crits"))? {
            let arr = item.as_array().filter(|a| a.len() == 3).ok_or_else(|| anyhow::anyhow!("bad crit"))?;
            let t = arr[0]
                .as_f64()
                .filter(|&t| valid_utc_time(t))
                .ok_or_else(|| anyhow::anyhow!("bad crit t"))?;
            let n = arr[1].as_i64().filter(|&n| n > 0).ok_or_else(|| anyhow::anyhow!("bad crit n"))?;
            let s = arr[2].as_str().ok_or_else(|| anyhow::anyhow!("bad crit spell"))?;
            crits.push((t, n, s.to_owned()));
        }

        let mut zones = Vec::new();
        for item in obj.get("zones").and_then(Value::as_array).ok_or_else(|| anyhow::anyhow!("bad zones"))? {
            let arr = item.as_array().filter(|a| a.len() == 3).ok_or_else(|| anyhow::anyhow!("bad zone"))?;
            let t = arr[0]
                .as_f64()
                .filter(|&t| valid_utc_time(t))
                .ok_or_else(|| anyhow::anyhow!("bad zone t"))?;
            let inst = arr[1].as_str().ok_or_else(|| anyhow::anyhow!("bad zone inst"))?;
            let name = arr[2].as_str().ok_or_else(|| anyhow::anyhow!("bad zone name"))?;
            zones.push((t, inst.to_owned(), name.to_owned()));
        }

        let mut breaks = Vec::new();
        for item in
            obj.get("breaks").and_then(Value::as_array).ok_or_else(|| anyhow::anyhow!("bad breaks"))?
        {
            let arr = item.as_array().filter(|a| a.len() == 2).ok_or_else(|| anyhow::anyhow!("bad break"))?;
            let a = arr[0]
                .as_f64()
                .filter(|&t| valid_utc_time(t))
                .ok_or_else(|| anyhow::anyhow!("bad break a"))?;
            let b = arr[1]
                .as_f64()
                .filter(|&t| valid_utc_time(t))
                .ok_or_else(|| anyhow::anyhow!("bad break b"))?;
            breaks.push((a, b));
        }

        let mut fights = Vec::new();
        for item in
            obj.get("fights").and_then(Value::as_array).ok_or_else(|| anyhow::anyhow!("bad fights"))?
        {
            let arr = item.as_array().filter(|a| a.len() == 4).ok_or_else(|| anyhow::anyhow!("bad fight"))?;
            let start = arr[0]
                .as_f64()
                .filter(|&t| valid_utc_time(t))
                .ok_or_else(|| anyhow::anyhow!("bad fight start"))?;
            let boss = arr[2].as_str().ok_or_else(|| anyhow::anyhow!("bad fight boss"))?.to_owned();
            let (end, ok) = if arr[1].is_null() && arr[3].is_null() {
                (None, None)
            } else {
                let e = arr[1]
                    .as_f64()
                    .filter(|&t| valid_utc_time(t))
                    .ok_or_else(|| anyhow::anyhow!("bad fight end"))?;
                let o = arr[3].as_bool().ok_or_else(|| anyhow::anyhow!("bad fight ok"))?;
                (Some(e), Some(o))
            };
            fights.push(Fight { start, end, boss, ok, encounter_id: String::new() });
        }

        let evidence = match obj.get("evidence") {
            None | Some(Value::Null) => None,
            Some(v) => Some(restore_evidence(v)?),
        };
        Ok(Self {
            moments,
            crits,
            zones,
            breaks,
            fights,
            last_at,
            out: parse_series("out")?,
            inc: parse_series("inc")?,
            evidence,
        })
    }

    pub fn choice(&self, index: usize) -> AnchorChoice {
        let m = &self.moments[index];
        let mut map = Map::new();
        map.insert("kind".into(), json!(m.kind));
        if let Some(who) = &m.who {
            map.insert("who".into(), json!(who));
        }
        if let Some(spell) = &m.spell {
            map.insert("spell".into(), json!(spell));
        }
        AnchorChoice { index, clock: format_utc_clock_ms(m.at), text: format_moment(&map) }
    }

    pub fn choices(&self) -> Vec<AnchorChoice> {
        (0..self.moments.len()).map(|i| self.choice(i)).collect()
    }

    pub fn match_frame(
        self,
        index: usize,
        video_t: f64,
        duration: f64,
        revision: Option<String>,
    ) -> Result<Pair> {
        ensure!(index < self.moments.len(), "Choose an event from the log.");
        ensure!(
            video_t.is_finite() && video_t >= 0.0 && video_t <= duration,
            "Choose a frame within the recording."
        );
        let rev = revision.unwrap_or_else(|| Uuid::new_v4().simple().to_string());
        Ok(Pair { snapshot: self, index, video_t, revision: rev })
    }
}

#[derive(Clone, Debug)]
pub struct Pair {
    pub snapshot: Snapshot,
    pub index: usize,
    pub video_t: f64,
    pub revision: String,
}

impl Pair {
    pub fn info(&self) -> SyncInfo {
        let event = self.snapshot.choice(self.index);
        SyncInfo {
            anchor: format!("{} · {}", event.clock, event.text),
            video_t: self.video_t,
            revision: self.revision.clone(),
        }
    }

    fn window(&self, elapsed: f64, duration: f64) -> Window {
        let origin = self.snapshot.moments[self.index].at - self.video_t;
        Window::new(Clock::simple(origin + elapsed), duration)
    }

    pub fn find(&self, elapsed: f64, duration: f64, query: &Query) -> Vec<FoundPlay> {
        query.find(&[&self.snapshot], &self.window(elapsed, duration))
    }

    pub fn gameplay(&self, elapsed: f64, duration: f64) -> Option<Map<String, Value>> {
        build_gameplay(&[&self.snapshot], &self.window(elapsed, duration))
    }

    pub fn build(&self, elapsed: f64, duration: f64) -> BuiltTimeline {
        let w = self.window(elapsed, duration);
        let logs = [&self.snapshot];
        let location = build_location(&logs, &w);
        let fights = build_fights(&logs, &w);
        let (heat_up, heat_down) = build_heat(&logs, &w);
        let moments = build_moments(&logs, &w, &location, &[]);
        BuiltTimeline {
            where_spans: location,
            boss_spans: fights,
            group_spans: Vec::new(),
            heat_up,
            heat_down,
            moments,
        }
    }
}
