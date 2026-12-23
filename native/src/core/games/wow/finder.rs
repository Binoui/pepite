use super::{
    expand_short_zone,
    gameplay::{Fact, flag_team, item_for_spell},
    multi_label,
    timeline::{LogSource, MULTI_GAP, Window, visits},
};
use crate::core::time_util::valid_iso_date;
use anyhow::{Result, bail};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct FoundPlay {
    pub t: f64,
    pub start: f64,
    pub end: f64,
    pub reason: String,
    pub zone: String,
    pub boss: String,
}

#[derive(Clone, Debug)]
struct RawPlay {
    at: f64,
    first: f64,
    last: f64,
    reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub game: String,
    pub action: String,
    pub zone: String,
    pub opponent: String,
    pub spell: String,
    pub boss: String,
    pub date: String,
    pub offset: usize,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            game: "wow".into(),
            action: "any".into(),
            zone: String::new(),
            opponent: String::new(),
            spell: String::new(),
            boss: String::new(),
            date: String::new(),
            offset: 0,
        }
    }
}

fn clean_filter(s: &str) -> Result<String> {
    if s.chars().count() > 128 || s.chars().any(char::is_control) {
        bail!("Search filters must be text of at most 128 characters.");
    }
    Ok(s.trim().to_lowercase())
}

impl Query {
    pub fn normalized(mut self) -> Result<Self> {
        self.game = clean_filter(&self.game)?;
        self.action = clean_filter(&self.action)?;
        let zone = clean_filter(&self.zone)?;
        self.zone = expand_short_zone(&zone).map(str::to_owned).unwrap_or(zone);
        self.opponent = clean_filter(&self.opponent)?;
        self.spell = clean_filter(&self.spell)?;
        self.boss = clean_filter(&self.boss)?;
        self.date = clean_filter(&self.date)?;
        if self.offset >= (1usize << 31) {
            bail!("Invalid search offset.");
        }
        if self.game != "wow"
            || !matches!(
                self.action.as_str(),
                "any" | "kill" | "double" | "triple" | "interrupt" | "death" | "flag" | "cast"
            )
        {
            bail!("Choose a supported WoW play.");
        }
        if !self.date.is_empty() && !valid_iso_date(&self.date) {
            bail!("Choose a date in YYYY-MM-DD format.");
        }
        if !self.opponent.is_empty() && matches!(self.action.as_str(), "death" | "flag") {
            bail!("This play has no known opponent.");
        }
        if !self.spell.is_empty() && matches!(self.action.as_str(), "death" | "kill" | "double" | "triple") {
            bail!("This play has no known spell.");
        }
        Ok(self)
    }

    pub fn find<T: LogSource>(&self, logs: &[&T], window: &Window) -> Vec<FoundPlay> {
        let mut out = Vec::new();
        for lg in logs {
            if lg.last_at() < window.t0 {
                continue;
            }
            let plays = match self.action.as_str() {
                "any" if self.spell.is_empty() && self.opponent.is_empty() => {
                    let mut combined = self.points(*lg, window);
                    combined.extend(self.carries(*lg, window));
                    combined.extend(self.places(*lg, window));
                    combined.sort_by(|a, b| a.at.total_cmp(&b.at));
                    combined
                }
                "double" | "triple" => self.streaks(*lg, window),
                "flag" => self.carries(*lg, window),
                _ => self.points(*lg, window),
            };
            for play in plays {
                let (_, zone, boss) = context_at(*lg, play.at);
                if !zone.to_lowercase().contains(&self.zone) || !boss.to_lowercase().contains(&self.boss) {
                    continue;
                }
                out.push(FoundPlay {
                    t: window.rel(play.at, 0.0),
                    start: window.rel(play.first, -15.0).max(0.0),
                    end: window.rel(play.last, 5.0).min(window.dur),
                    reason: play.reason,
                    zone,
                    boss,
                });
            }
        }
        out
    }

    fn matches_spell(&self, event: &Fact) -> bool {
        if self.spell.is_empty() {
            return true;
        }
        if event.spell.as_deref().is_some_and(|s| s.to_lowercase().contains(&self.spell)) {
            return true;
        }
        if let Some(sid) = event.spell_id {
            if self.spell == sid.to_string() {
                return true;
            }
            if let Some((item_id, name)) = item_for_spell(sid)
                && (self.spell == item_id.to_string() || name.to_lowercase().contains(&self.spell))
            {
                return true;
            }
        }
        if event.kind == "interrupt" {
            let intr = event.fields.get("interrupted").and_then(Value::as_str).unwrap_or("");
            let intr_id = event
                .fields
                .get("interrupted_id")
                .and_then(Value::as_i64)
                .map(|n| n.to_string())
                .unwrap_or_default();
            return intr.to_lowercase().contains(&self.spell) || self.spell == intr_id;
        }
        false
    }

    fn points<T: LogSource>(&self, log: &T, w: &Window) -> Vec<RawPlay> {
        let mut out = Vec::new();
        for event in events_in(log, w.t0, w.t1) {
            let mine = event.actor.as_deref() == Some(event.player.as_str());
            let other = if mine { event.target.as_deref() } else { event.actor.as_deref() };
            if !self.opponent.is_empty()
                && !other.is_some_and(|o| o != event.player && o.to_lowercase().contains(&self.opponent))
            {
                continue;
            }
            if !self.matches_spell(event) {
                continue;
            }
            let reason = if event.kind == "killing_blow" && matches!(self.action.as_str(), "any" | "kill") {
                format!("Killed {}", event.target.as_deref().unwrap_or(""))
            } else if event.kind == "death" && matches!(self.action.as_str(), "any" | "death") {
                "You died".into()
            } else if event.kind == "interrupt" && mine && matches!(self.action.as_str(), "any" | "interrupt")
            {
                let target = other.map(|o| format!("{o}'s ")).unwrap_or_default();
                let interrupted = event.fields.get("interrupted").and_then(Value::as_str).unwrap_or("");
                let spell = event.spell.as_deref().unwrap_or("");
                format!("Interrupted {target}{interrupted} with {spell}")
            } else if event.kind == "cast_success" && mine && matches!(self.action.as_str(), "any" | "cast") {
                if self.action == "any" && self.opponent.is_empty() && self.spell.is_empty() {
                    continue;
                }
                let target =
                    other.filter(|&o| o != event.player).map(|o| format!(" on {o}")).unwrap_or_default();
                format!("Used {}{target}", ability_label(event))
            } else if self.action == "any"
                && (!self.opponent.is_empty() || !self.spell.is_empty())
                && matches!(event.kind.as_str(), "damage" | "heal" | "missed")
            {
                let ability = event
                    .spell
                    .as_deref()
                    .or_else(|| event.fields.get("environment").and_then(Value::as_str))
                    .unwrap_or("Damage");
                let actor = event.actor.as_deref().unwrap_or("Environment");
                let target = event.target.as_deref().unwrap_or("Unknown");
                format!("{actor} → {target} · {ability} · {}", event.kind)
            } else {
                continue;
            };
            out.push(RawPlay { at: event.at, first: event.at, last: event.at, reason });
        }
        out
    }

    fn streaks<T: LogSource>(&self, log: &T, w: &Window) -> Vec<RawPlay> {
        let min_len = if self.action == "triple" { 3 } else { 2 };
        let mut out = Vec::new();
        for hits in kill_groups(log, w) {
            if hits.len() < min_len {
                continue;
            }
            if !self.opponent.is_empty()
                && !hits
                    .iter()
                    .any(|h| h.target.as_deref().is_some_and(|t| t.to_lowercase().contains(&self.opponent)))
            {
                continue;
            }
            let first = hits[0].at;
            let last = hits.last().unwrap().at;
            let title = multi_label(hits.len());
            let names: Vec<&str> = hits.iter().filter_map(|h| h.target.as_deref()).collect();
            out.push(RawPlay {
                at: last,
                first,
                last,
                reason: format!("{title} · {} in {:.3} s", names.join(", "), w.duration(first, last)),
            });
        }
        out
    }

    fn carries<T: LogSource>(&self, log: &T, w: &Window) -> Vec<RawPlay> {
        let Some(evidence) = log.evidence_opt() else { return Vec::new() };
        let mut out = Vec::new();
        for aura in &evidence.auras {
            if aura.kind != "flag_carry" {
                continue;
            }
            let start = aura.at.max(w.t0);
            let end = aura.fields.get("end").and_then(Value::as_f64).unwrap_or(w.t1).min(w.t1);
            if end <= start {
                continue;
            }
            let mut focus = start;
            let observed = end.min(log.last_at());
            let flag = aura.spell_id.and_then(flag_team).unwrap_or("Flag");
            let mut reason = format!("{flag} flag carry · {:.3} s observed", w.duration(start, observed));
            if !self.spell.is_empty() {
                let found = events_in(log, start, end).into_iter().find(|e| {
                    e.kind == "cast_success"
                        && e.actor.as_deref() == Some(e.player.as_str())
                        && e.player == aura.player
                        && self.matches_spell(e)
                });
                let Some(used) = found else { continue };
                focus = used.at;
                reason.push_str(&format!(" · Used {}", ability_label(used)));
            }
            out.push(RawPlay { at: focus, first: start, last: observed, reason });
        }
        out
    }

    fn places<T: LogSource>(&self, log: &T, w: &Window) -> Vec<RawPlay> {
        let mut out = Vec::new();
        if !self.boss.is_empty() {
            for fi in log.fights() {
                let stop = fi.end.unwrap_or_else(|| log.last_at());
                if fi.start < w.t1 && stop > w.t0 {
                    let at = fi.start.max(w.t0);
                    out.push(RawPlay {
                        at,
                        first: at,
                        last: stop,
                        reason: format!("Encounter with {}", fi.boss),
                    });
                }
            }
        } else if !self.zone.is_empty() {
            for (start, end, zone, _) in visits(&[log]) {
                if start < w.t1 && end > w.t0 {
                    let at = start.max(w.t0);
                    let reason = if start >= w.t0 { format!("Entered {zone}") } else { format!("In {zone}") };
                    out.push(RawPlay { at, first: at, last: at, reason });
                }
            }
        }
        out
    }
}

fn events_in<T: LogSource>(log: &T, start: f64, end: f64) -> &[Fact] {
    let Some(ev) = log.evidence_opt() else { return &[] };
    let lo = ev.events.partition_point(|f| f.at < start);
    let hi = lo + ev.events[lo..].partition_point(|f| f.at < end);
    &ev.events[lo..hi]
}

fn ability_label(event: &Fact) -> String {
    let spell = event.spell.as_deref().unwrap_or("");
    if let Some(sid) = event.spell_id
        && let Some((_, name)) = item_for_spell(sid)
    {
        return format!("{name} ({spell})");
    }
    spell.to_owned()
}

fn kill_groups<'a, T: LogSource>(log: &'a T, w: &Window) -> Vec<Vec<&'a Fact>> {
    let mut out = Vec::new();
    let mut streak: Vec<&Fact> = Vec::new();
    for event in events_in(log, w.t0, w.t1) {
        let kill = event.kind == "killing_blow";
        if !streak.is_empty() {
            let last = streak.last().unwrap();
            let first = streak[0];
            if event.kind == "death"
                || event.player != last.player
                || w.duration(last.at, event.at) > MULTI_GAP
                || (kill && context_at(log, event.at).0 > first.at)
            {
                out.push(std::mem::take(&mut streak));
            }
        }
        if kill && streak.iter().all(|h| h.target != event.target) {
            streak.push(event);
        }
    }
    if !streak.is_empty() {
        out.push(streak);
    }
    out
}

fn context_at<T: LogSource>(log: &T, at: f64) -> (f64, String, String) {
    let breaks = log.breaks();
    let login = breaks.partition_point(|&(_, b)| b <= at);
    let mut since = if login > 0 { breaks[login - 1].1 } else { 0.0 };
    let mut zone = String::new();
    let mut boss = String::new();

    let zones = log.zones();
    let mut visit = zones.partition_point(|z| z.0 <= at);
    if visit > 0 {
        visit -= 1;
        if zones[visit].0 >= since {
            while visit > 0
                && zones[visit - 1].0 >= since
                && zones[visit - 1].1 == zones[visit].1
                && zones[visit - 1].2 == zones[visit].2
            {
                visit -= 1;
            }
            since = zones[visit].0;
            zone = zones[visit].2.clone();
        }
    }

    let fights = log.fights();
    let fi_idx = fights.partition_point(|f| f.start <= at);
    if fi_idx > 0 {
        let fi = &fights[fi_idx - 1];
        if fi.start >= since && fi.end.is_none_or(|e| at < e) {
            boss = fi.boss.clone();
        }
    }
    (since, zone, boss)
}
