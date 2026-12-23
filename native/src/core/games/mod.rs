pub mod cs2;
pub mod wow;

use super::{
    clock::Clock,
    config::Config,
    imports::Session,
    store::Part,
    time_util::{now_epoch, round_n},
};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Mutex;
use wow::{
    finder::{FoundPlay, Query},
    timeline::CombatLogs,
};

const SUMMARY_TTL: f64 = 60.0;
const LIVE_TTL: f64 = 15.0;

pub fn game_title(game_id: &str) -> String {
    match game_id {
        "wow" => "World of Warcraft".into(),
        "cs2" => "Counter-Strike 2".into(),
        "imported" => "Imported".into(),
        other => other.to_owned(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlaceCount {
    pub name: String,
    pub n: usize,
}

#[derive(Clone, Debug, Default)]
pub struct KindCount {
    pub n: usize,
    pub one: &'static str,
    pub many: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct PartSummary {
    pub places: Vec<PlaceCount>,
    pub counts: Vec<KindCount>,
}

#[derive(Clone, Debug)]
pub struct BuiltMoment {
    pub t: f64,
    pub kind: String,
    pub text: String,
    pub multi: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct BuiltZone {
    pub a: f64,
    pub b: f64,
    pub label: String,
}

#[derive(Clone, Debug, Default)]
pub struct PartTimeline {
    pub moments: Vec<BuiltMoment>,
    pub tags: Vec<f64>,
    pub heat_up: Vec<i64>,
    pub heat_down: Vec<i64>,
    pub zones: Vec<BuiltZone>,
}

struct RawBuild {
    places_spans: Vec<Map<String, Value>>,
    heat_up: Vec<i64>,
    heat_down: Vec<i64>,
    moments: Vec<Map<String, Value>>,
}

type SummaryKey = (String, usize);
type SummaryCacheEntry = (f64, i64, Option<String>, PartSummary);

pub struct Timelines {
    pub game_id: String,
    wow_logs: Option<CombatLogs>,
    summaries: Mutex<HashMap<SummaryKey, SummaryCacheEntry>>,
}

impl Timelines {
    pub fn for_game(game_id: &str, cfg: &Config) -> Self {
        let wow_logs = (game_id == "wow").then(|| CombatLogs::new(cfg.wow.clone()));
        Self { game_id: game_id.to_owned(), wow_logs, summaries: Mutex::new(HashMap::new()) }
    }

    pub fn empty() -> Self {
        Self { game_id: String::new(), wow_logs: None, summaries: Mutex::new(HashMap::new()) }
    }

    fn build_raw(&self, session: &Session, clock: Clock, dur: f64) -> RawBuild {
        if let Session::Import(imp) = session {
            if let Some(pair) = &imp.pair {
                let built = pair.build(clock.wall(0.0), dur);
                return RawBuild {
                    places_spans: built.where_spans,
                    heat_up: built.heat_up,
                    heat_down: built.heat_down,
                    moments: built.moments,
                };
            }
            return RawBuild {
                places_spans: Vec::new(),
                heat_up: Vec::new(),
                heat_down: Vec::new(),
                moments: Vec::new(),
            };
        }

        if let Some(logs) = &self.wow_logs {
            let built = logs.build(clock, dur);
            return RawBuild {
                places_spans: built.where_spans,
                heat_up: built.heat_up,
                heat_down: built.heat_down,
                moments: built.moments,
            };
        }

        if self.game_id == "cs2" {
            let events = session.events();
            let built = cs2::timeline::build(&events, clock.wall(0.0), dur);
            return RawBuild {
                places_spans: built.map_spans,
                heat_up: Vec::new(),
                heat_down: Vec::new(),
                moments: built.moments,
            };
        }

        RawBuild { places_spans: Vec::new(), heat_up: Vec::new(), heat_down: Vec::new(), moments: Vec::new() }
    }

    pub fn find(&self, session: &Session, part: &Part, query: &Query) -> Vec<FoundPlay> {
        if let Session::Import(imp) = session {
            if let Some(pair) = &imp.pair {
                return pair.find(part.offset, part.duration, query);
            }
            return Vec::new();
        }
        if let Some(logs) = &self.wow_logs {
            return logs.find(session.clock(Some(part)), part.duration, query);
        }
        Vec::new()
    }

    pub fn gameplay(&self, session: &Session, start: f64, duration: f64) -> Option<Map<String, Value>> {
        if let Session::Import(imp) = session {
            return imp.pair.as_deref().and_then(|p| p.gameplay(start, duration));
        }
        let logs = self.wow_logs.as_ref()?;
        let base_clock = session.clock(None);
        let shifted = Clock::new(base_clock.start, start, base_clock.steps);
        let mut data = logs.gameplay(shifted, duration)?;
        let player = data.get("player").cloned().unwrap_or(Value::Null);
        let tags = session.tags();
        let mut added = false;
        if let Some(events) = data.get_mut("events").and_then(Value::as_array_mut) {
            for (i, t) in tags.into_iter().enumerate() {
                let at = round_n(t - start, 6);
                if (0.0..duration).contains(&at) {
                    added = true;
                    events.push(json!({
                        "id": format!("desktop-{i}"),
                        "source": "desktop",
                        "type": "tag",
                        "t": at,
                        "actor": player,
                    }));
                }
            }
            events.sort_by(|a, b| {
                let ta = a.get("t").and_then(Value::as_f64).unwrap_or(0.0);
                let tb = b.get("t").and_then(Value::as_f64).unwrap_or(0.0);
                ta.total_cmp(&tb)
            });
        }
        if added && let Some(sources) = data.get_mut("sources").and_then(Value::as_object_mut) {
            sources.insert("desktop".into(), json!({"kind": "player", "scope": "Desktop tags"}));
        }
        Some(data)
    }

    pub fn of_part(&self, session: &Session, part: &Part) -> PartTimeline {
        let clock = session.clock(Some(part));
        let built = self.build_raw(session, clock.clone(), part.duration);
        let end = if part.live { f64::INFINITY } else { part.duration };

        let moments = built
            .moments
            .iter()
            .map(|m| {
                let t = m.get("t").and_then(Value::as_f64).unwrap_or(0.0);
                let kind = m.get("kind").and_then(Value::as_str).unwrap_or("").to_owned();
                let text = self.format_moment(m);
                let multi = m.get("multi").and_then(Value::as_u64).map(|n| n as usize);
                BuiltMoment { t, kind, text, multi }
            })
            .collect();

        let tags = session
            .tags()
            .into_iter()
            .map(|s| round_n(clock.of_session(s), 3))
            .filter(|&t| t >= 0.0 && t <= end)
            .collect();

        let zones = built
            .places_spans
            .into_iter()
            .filter_map(|span| {
                let a = span.get("a").and_then(Value::as_f64)?;
                let b = span.get("b").and_then(Value::as_f64)?;
                let label = span.get("label").and_then(Value::as_str).unwrap_or("").to_owned();
                (!label.is_empty() && b > a).then_some(BuiltZone { a, b, label })
            })
            .collect();

        PartTimeline { moments, tags, heat_up: built.heat_up, heat_down: built.heat_down, zones }
    }

    fn format_moment(&self, m: &Map<String, Value>) -> String {
        match self.game_id.as_str() {
            "wow" => wow::format_moment(m),
            "cs2" => cs2::format_moment(m),
            _ => m.get("kind").and_then(Value::as_str).unwrap_or("").to_owned(),
        }
    }

    pub fn events(&self, session: &Session, a: f64, b: f64) -> Vec<Map<String, Value>> {
        let a = round_n(a, 6);
        let b = round_n(b, 6);
        let mut evs: Vec<Map<String, Value>> = Vec::new();
        for part in session.parts() {
            if round_n(part.offset, 6) >= b || round_n(part.offset + part.duration, 6) <= a {
                continue;
            }
            let clock = session.clock(Some(&part));
            let built = self.build_raw(session, clock.clone(), part.duration);
            let mut selected = Vec::new();
            for m in built.moments {
                let mt = m.get("t").and_then(Value::as_f64).unwrap_or(0.0);
                let t = round_n(clock.session(mt), 6);
                if t < a || t > b {
                    continue;
                }
                let mut event = m.clone();
                event.insert("t".into(), json!(round_n(t - a, 3)));
                if mt != 0.0 || !evs.contains(&event) {
                    selected.push(event);
                }
            }
            evs.extend(selected);
        }
        for t in session.tags() {
            if t >= a && t <= b {
                let mut m = Map::new();
                m.insert("t".into(), json!(round_n(t - a, 3)));
                m.insert("kind".into(), json!("tag"));
                evs.push(m);
            }
        }
        evs.sort_by(|x, y| {
            let tx = x.get("t").and_then(Value::as_f64).unwrap_or(0.0);
            let ty = y.get("t").and_then(Value::as_f64).unwrap_or(0.0);
            tx.total_cmp(&ty)
        });
        evs
    }

    pub fn summary(&self, session: &Session, part: &Part) -> PartSummary {
        let key = (session.name().to_owned(), part.index);
        let now = now_epoch();
        let revision = session.pair().map(|p| p.revision.clone());
        let ttl = if part.live { LIVE_TTL } else { SUMMARY_TTL };
        let dur_sec = part.duration as i64;
        if let Ok(cache) = self.summaries.lock()
            && let Some((cached_at, cached_dur, cached_rev, summary)) = cache.get(&key)
            && *cached_dur == dur_sec
            && *cached_rev == revision
            && now - cached_at < ttl
        {
            return summary.clone();
        }
        let built = self.build_raw(session, session.clock(Some(part)), part.duration);
        let out =
            PartSummary { places: self.places(&built.places_spans), counts: self.counts(&built.moments) };
        if let Ok(mut cache) = self.summaries.lock() {
            cache.insert(key, (now, dur_sec, revision, out.clone()));
        }
        out
    }

    fn places(&self, spans: &[Map<String, Value>]) -> Vec<PlaceCount> {
        let is_wow = self.game_id == "wow";
        let is_cs2 = self.game_id == "cs2";
        if !is_wow && !is_cs2 {
            return Vec::new();
        }
        let mut order: Vec<String> = Vec::new();
        let mut major: HashMap<String, usize> = HashMap::new();
        let mut minor_spent: HashMap<String, f64> = HashMap::new();

        for x in spans {
            let label = x.get("label").and_then(Value::as_str).unwrap_or("");
            let kind = x.get("kind").and_then(Value::as_str).unwrap_or("");
            if label.is_empty() || (is_wow && kind == "loading") {
                continue;
            }
            if is_wow && kind == "world" {
                let a = x.get("a").and_then(Value::as_f64).unwrap_or(0.0);
                let b = x.get("b").and_then(Value::as_f64).unwrap_or(0.0);
                *minor_spent.entry(label.to_owned()).or_insert(0.0) += b - a;
            } else {
                if !major.contains_key(label) {
                    order.push(label.to_owned());
                }
                *major.entry(label.to_owned()).or_insert(0) += 1;
            }
        }

        let shorten = |name: &str| -> String {
            if is_wow { wow::short_zone(name).to_owned() } else { name.to_owned() }
        };

        if !major.is_empty() {
            return order
                .into_iter()
                .map(|name| PlaceCount { n: major[&name], name: shorten(&name) })
                .collect();
        }
        let mut minor_list: Vec<(String, f64)> = minor_spent.into_iter().collect();
        minor_list.sort_by(|a, b| b.1.total_cmp(&a.1));
        minor_list.into_iter().take(2).map(|(name, _)| PlaceCount { name: shorten(&name), n: 1 }).collect()
    }

    fn counts(&self, moments: &[Map<String, Value>]) -> Vec<KindCount> {
        let mut out = Vec::new();
        let mut push = |n: usize, one: &'static str, many: &'static str| {
            if n > 0 {
                out.push(KindCount { n, one, many });
            }
        };
        let count_kind = |kind: &str| {
            moments.iter().filter(|m| m.get("kind").and_then(Value::as_str) == Some(kind)).count()
        };
        let count_streaks = |kind: &str| {
            moments
                .iter()
                .filter(|m| {
                    m.get("kind").and_then(Value::as_str) == Some(kind)
                        && m.get("multi").and_then(Value::as_u64) == Some(2)
                })
                .count()
        };

        match self.game_id.as_str() {
            "wow" => {
                push(count_kind("kill"), "kill", "kills");
                push(count_streaks("kill"), "multi-kill", "multi-kills");
                push(count_kind("death"), "death", "deaths");
            }
            "cs2" => {
                push(count_kind("kill"), "kill", "kills");
                push(count_streaks("kill"), "multi-kill", "multi-kills");
            }
            _ => {}
        }
        out
    }

    pub fn headline(&self, events: &[Value]) -> Vec<KindCount> {
        if !matches!(self.game_id.as_str(), "wow" | "cs2") {
            return Vec::new();
        }
        let n = events.iter().filter(|e| e.get("kind").and_then(Value::as_str) == Some("kill")).count();
        if n > 0 { vec![KindCount { n, one: "kill", many: "kills" }] } else { Vec::new() }
    }
}
