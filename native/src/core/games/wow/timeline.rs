use super::{
    addon::enrich,
    finder::{FoundPlay, Query},
    gameplay::{Evidence, item_for_spell, records, valid_label},
    parse::{Fight, Log, Moment, kind_of},
};
use crate::core::{
    clock::Clock,
    hash::blake2s_hex,
    time_util::{event_time, local_year, local_ymdhms_to_epoch, parse_wow_logfile_stamp, round_n},
};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

pub const MULTI_GAP: f64 = 10.0;
const BIG_SHARE: f64 = 0.03;
const BIG_GAP: f64 = 20.0;
const GROUP_STEP: f64 = 60.0;

static LOADING_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d\d)/(\d\d) (\d\d):(\d\d):(\d\d\.\d+)\s+Loading Screen (Enable|Disable)").unwrap()
});

#[derive(Clone, Debug)]
pub struct Window {
    pub clock: Clock,
    pub dur: f64,
    pub t0: f64,
    pub t1: f64,
}

impl Window {
    pub fn new(clock: Clock, dur: f64) -> Self {
        let t0 = clock.wall(0.0);
        let t1 = clock.wall(dur);
        Self { clock, dur, t0, t1 }
    }

    pub fn rel(&self, wall: f64, offset: f64) -> f64 {
        round_n(self.clock.of_wall(wall) + offset, 3)
    }

    pub fn duration(&self, start: f64, end: f64) -> f64 {
        self.clock.of_wall(end) - self.clock.of_wall(start)
    }

    pub fn clip(&self, a: f64, b: f64) -> Option<(f64, f64)> {
        (b > self.t0 && a < self.t1).then(|| (self.rel(a.max(self.t0), 0.0), self.rel(b.min(self.t1), 0.0)))
    }
}

pub trait LogSource {
    fn moments(&self) -> &[Moment];
    fn crits(&self) -> &[(f64, i64, String)];
    fn zones(&self) -> &[(f64, String, String)];
    fn breaks(&self) -> &[(f64, f64)];
    fn fights(&self) -> &[Fight];
    fn last_at(&self) -> f64;
    fn out_heat(&self) -> &HashMap<i64, i64>;
    fn inc_heat(&self) -> &HashMap<i64, i64>;
    fn evidence_opt(&self) -> Option<&Evidence>;
    fn file_name(&self) -> Option<&str>;
}

impl LogSource for Log {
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
        Some(self.evidence())
    }
    fn file_name(&self) -> Option<&str> {
        self.path.as_deref().and_then(|p| p.file_name()).and_then(|n| n.to_str())
    }
}

pub fn visits<T: LogSource>(logs: &[&T]) -> Vec<(f64, f64, String, String)> {
    let mut marks: Vec<(f64, u8, String, String)> = Vec::new();
    for lg in logs {
        for (at, inst, name) in lg.zones() {
            marks.push((*at, 0, inst.clone(), name.clone()));
        }
        for (a, _) in lg.breaks() {
            marks.push((*a, 1, String::new(), String::new()));
        }
        if lg.last_at() != 0.0 {
            marks.push((lg.last_at(), 1, String::new(), String::new()));
        }
    }
    marks.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));
    let mut spans = Vec::new();
    let mut cur: Option<(f64, String, String)> = None;
    for (at, is_break, inst, name) in marks {
        if let Some((start, c_inst, c_name)) = &cur
            && (is_break != 0 || name != *c_name)
        {
            spans.push((*start, at, c_name.clone(), c_inst.clone()));
            cur = None;
        }
        if is_break == 0 && cur.is_none() {
            cur = Some((at, inst, name));
        }
    }
    spans
}

fn build_location<T: LogSource>(
    logs: &[&T],
    w: &Window,
    entries: &mut Vec<Moment>,
) -> Vec<Map<String, Value>> {
    let mut out = Vec::new();
    for (a, b, name, inst) in visits(logs) {
        if let Some((ca, cb)) = w.clip(a, b)
            && cb - ca >= 3.0
        {
            let kind = kind_of(&inst, &name);
            // A zone already active when recording began is context. Keep the
            // original entry time so clipping a span at a split cannot move it.
            if kind != "world" && round_n(a - w.clock.start, 6) > 0.0 {
                entries.push(Moment { at: a, kind: "zone".into(), who: Some(name.clone()), spell: None });
            }
            let mut m = Map::new();
            m.insert("a".into(), json!(ca));
            m.insert("b".into(), json!(cb));
            m.insert("kind".into(), json!(kind));
            m.insert("label".into(), json!(name));
            out.push(m);
        }
    }
    out
}

pub fn build_fights<T: LogSource>(logs: &[&T], w: &Window) -> Vec<Map<String, Value>> {
    let mut out = Vec::new();
    for lg in logs {
        for fi in lg.fights() {
            let b = fi.end.unwrap_or_else(|| lg.last_at());
            if let Some((ca, cb)) = w.clip(fi.start, b) {
                let kind = match fi.ok {
                    Some(true) => "killed",
                    Some(false) => "wipe",
                    None => "pulled",
                };
                let mut m = Map::new();
                m.insert("a".into(), json!(ca));
                m.insert("b".into(), json!(cb));
                m.insert("kind".into(), json!(kind));
                m.insert("label".into(), json!(fi.boss));
                out.push(m);
            }
        }
    }
    out.sort_by(|x, y| {
        let ax = x.get("a").and_then(Value::as_f64).unwrap_or(0.0);
        let ay = y.get("a").and_then(Value::as_f64).unwrap_or(0.0);
        ax.total_cmp(&ay)
    });
    out
}

pub fn build_group(logs: &[&Log], w: &Window) -> Vec<Map<String, Value>> {
    let mut intervals: HashMap<(String, String), Vec<(f64, f64)>> = HashMap::new();
    for lg in logs {
        for (k, ivs) in &lg.seen {
            intervals.entry(k.clone()).or_default().extend(ivs.iter().copied());
        }
    }
    struct SpanAcc {
        a: f64,
        b: f64,
        party: Vec<String>,
        raid: usize,
    }
    let mut acc: Vec<SpanAcc> = Vec::new();
    let mut prev = String::new();
    let steps = (w.dur / GROUP_STEP).floor() as usize;
    for i in 0..=steps {
        let a = w.clock.wall(i as f64 * GROUP_STEP);
        let b = w.clock.wall(w.dur.min((i + 1) as f64 * GROUP_STEP));
        let mut here: Vec<&(String, String)> = Vec::new();
        for (k, ivs) in &intervals {
            if ivs.iter().any(|&(x, y)| x <= b && y >= a) {
                here.push(k);
            }
        }
        let names: BTreeSet<&str> = here.iter().map(|(n, _)| n.as_str()).collect();
        let raid = names.len();
        let key =
            if raid > 5 { "raid".to_owned() } else { names.iter().copied().collect::<Vec<_>>().join(", ") };
        if !key.is_empty() && key == prev {
            if let Some(last) = acc.last_mut() {
                last.b = w.rel(b, 0.0);
                last.raid = last.raid.max(raid);
            }
        } else if !key.is_empty() {
            let party: Vec<String> = if raid > 5 {
                let set: BTreeSet<&str> =
                    here.iter().filter(|(_, kind)| kind == "party").map(|(n, _)| n.as_str()).collect();
                set.into_iter().map(str::to_owned).collect()
            } else {
                names.into_iter().map(str::to_owned).collect()
            };
            acc.push(SpanAcc { a: w.rel(a, 0.0), b: w.rel(b, 0.0), party, raid });
        }
        prev = key;
    }
    acc.into_iter()
        .map(|g| {
            let mut m = Map::new();
            m.insert("a".into(), json!(g.a));
            m.insert("b".into(), json!(g.b));
            if g.raid > 5 {
                m.insert("kind".into(), json!("raid"));
                m.insert("label".into(), json!(format!("Raid · up to {} players", g.raid)));
            } else {
                m.insert("kind".into(), json!("party"));
                m.insert("label".into(), json!(format!("Party: {}", g.party.join(", "))));
            }
            m
        })
        .collect()
}

pub fn build_heat<T: LogSource>(logs: &[&T], w: &Window) -> (Vec<i64>, Vec<i64>) {
    let n = (w.dur.max(0.0) as usize) + 1;
    let mut out = vec![0i64; n];
    let mut taken = vec![0i64; n];
    for lg in logs {
        for (&sec, &amt) in lg.out_heat() {
            let i = w.clock.of_wall(sec as f64).floor() as isize;
            if i >= 0 && (i as usize) < n {
                out[i as usize] += amt;
            }
        }
        for (&sec, &amt) in lg.inc_heat() {
            let i = w.clock.of_wall(sec as f64).floor() as isize;
            if i >= 0 && (i as usize) < n {
                taken[i as usize] += amt;
            }
        }
    }
    (out, taken)
}

fn build_moments<T: LogSource>(logs: &[&T], w: &Window, entries: &[Moment]) -> Vec<Map<String, Value>> {
    let mut all_moments: Vec<&Moment> = logs.iter().flat_map(|lg| lg.moments()).chain(entries).collect();
    all_moments.sort_by(|a, b| a.at.total_cmp(&b.at));

    let mut out: Vec<Map<String, Value>> = Vec::new();
    let mut streak = 0usize;
    let mut last_kill: Option<f64> = None;
    for e in all_moments {
        let at = w.clock.of_wall(e.at);
        if e.kind == "kill" {
            streak = if last_kill.is_some_and(|prev| at - prev <= MULTI_GAP) { streak + 1 } else { 1 };
            last_kill = Some(at);
        }
        if let Some(t) = event_time(at, 0.0, w.dur) {
            let mut m = Map::new();
            m.insert("t".into(), json!(t));
            m.insert("kind".into(), json!(e.kind));
            if let Some(who) = &e.who {
                m.insert("who".into(), json!(who));
            }
            if let Some(spell) = &e.spell {
                m.insert("spell".into(), json!(spell));
            }
            if e.kind == "kill" && streak > 1 {
                m.insert("multi".into(), json!(streak));
            }
            out.push(m);
        }
    }

    // Rank the whole source part before applying the user's cut.
    let mut crits: Vec<_> = logs
        .iter()
        .flat_map(|lg| lg.crits())
        .filter_map(|(at, amount, spell)| {
            let t = event_time(w.clock.of_wall(*at), 0.0, w.dur)?;
            Some((t, *amount, spell.as_str()))
        })
        .collect();
    crits.sort_by_key(|&(_, amount, _)| std::cmp::Reverse(amount));
    if crits.len() >= 20 {
        let take = ((crits.len() as f64 * BIG_SHARE) as usize).max(1);
        let mut big: Vec<(f64, i64, &str)> = Vec::new();
        for (t, amount, spell) in crits.into_iter().take(take) {
            if big.iter().all(|b| (t - b.0).abs() > BIG_GAP) {
                big.push((t, amount, spell));
            }
        }
        for (at, amount, spell) in big {
            let mut m = Map::new();
            m.insert("t".into(), json!(at));
            m.insert("kind".into(), json!("big"));
            m.insert("who".into(), json!(spell));
            m.insert("amount".into(), json!(amount));
            out.push(m);
        }
    }

    out.sort_by(|a, b| {
        let ta = a.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        let tb = b.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        ta.total_cmp(&tb)
    });
    out
}

pub fn build_gameplay<T: LogSource>(logs: &[&T], w: &Window) -> Option<Map<String, Value>> {
    let mut events: Vec<Value> = Vec::new();
    let mut states: Vec<Value> = Vec::new();
    let mut players: Map<String, Value> = Map::new();
    let mut items: BTreeMap<i64, Value> = BTreeMap::new();
    let mut player: Option<String> = None;
    let mut first: Option<(f64, usize)> = None;

    for (idx, lg) in logs.iter().enumerate() {
        let Some(evidence) = lg.evidence_opt() else { continue };
        if lg.last_at() < w.t0 {
            continue;
        }
        let prefix = match lg.file_name() {
            Some(name) => format!("log-{}-", blake2s_hex(name.as_bytes(), 6)),
            None => "log-".to_owned(),
        };
        for (fact, row) in records(evidence, &prefix, &w.clock, w.dur) {
            if let Some(ref p) = player {
                if *p != fact.player {
                    return None;
                }
            } else {
                player = Some(fact.player.clone());
                players.insert(fact.player.clone(), json!({}));
            }
            if first.is_none_or(|(at, _)| fact.at < at) {
                first = Some((fact.at, idx));
            }
            for role in ["actor", "target"] {
                if let Some(name) = row.get(role).and_then(Value::as_str) {
                    players.entry(name.to_owned()).or_insert_with(|| json!({}));
                }
            }
            if let Some(sid) = row.get("spell_id").and_then(Value::as_i64)
                && let Some((item_id, name)) = item_for_spell(sid)
            {
                items
                    .insert(sid, json!({"item_id": item_id, "name": name, "spell_id": sid, "source": "log"}));
            }
            if row.contains_key("t") {
                events.push(Value::Object(row));
            } else {
                states.push(Value::Object(row));
            }
        }
    }

    let (first_at, first_idx) = first?;
    let player = player?;
    let mut context = Map::new();
    context.insert("players".into(), Value::Object(players));
    let at = first_at.max(w.t0);
    let lg = logs[first_idx];
    let since = lg.breaks().iter().filter(|&&(_, b)| b <= at).map(|&(_, b)| b).fold(0.0_f64, f64::max);
    if let Some((_, inst, name)) = lg.zones().iter().rev().find(|(zt, _, _)| *zt >= since && *zt <= at)
        && valid_label(name)
    {
        let activity = kind_of(inst, name);
        context.insert("zone".into(), json!(name));
        context.insert("activity".into(), json!(if activity == "bg" { "battleground" } else { activity }));
        if !inst.is_empty()
            && inst.len() <= 10
            && inst.bytes().all(|b| b.is_ascii_digit())
            && let Ok(zid) = inst.parse::<i64>()
        {
            context.insert("zone_id".into(), json!(zid));
        }
    }
    if !items.is_empty() {
        context.insert("items".into(), Value::Array(items.into_values().collect()));
    }
    events.sort_by(|a, b| {
        let ta = a.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        let tb = b.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        ta.total_cmp(&tb)
    });
    states.sort_by(|a, b| {
        let sa = a.get("start").and_then(Value::as_f64).unwrap_or(0.0);
        let sb = b.get("start").and_then(Value::as_f64).unwrap_or(0.0);
        sa.total_cmp(&sb)
    });

    let mut out = Map::new();
    out.insert("player".into(), json!(player));
    out.insert("context".into(), Value::Object(context));
    out.insert(
        "sources".into(),
        json!({"log": {"kind": "combat_log", "scope": "Events and auras involving the player. Item names use spell ID lookups."}}),
    );
    out.insert("events".into(), Value::Array(events));
    out.insert("states".into(), Value::Array(states));
    Some(out)
}

#[derive(Default)]
pub struct BuiltTimeline {
    pub where_spans: Vec<Map<String, Value>>,
    pub boss_spans: Vec<Map<String, Value>>,
    pub group_spans: Vec<Map<String, Value>>,
    pub heat_up: Vec<i64>,
    pub heat_down: Vec<i64>,
    pub moments: Vec<Map<String, Value>>,
}

impl BuiltTimeline {
    pub(super) fn build<T: LogSource>(logs: &[&T], w: &Window) -> Self {
        let mut built = Self::editor(logs, w, true);
        built.boss_spans = build_fights(logs, w);
        built
    }

    pub(super) fn editor<T: LogSource>(logs: &[&T], w: &Window, heat: bool) -> Self {
        let mut entries = Vec::new();
        let where_spans = build_location(logs, w, &mut entries);
        let (heat_up, heat_down) = if heat { build_heat(logs, w) } else { Default::default() };
        Self { where_spans, heat_up, heat_down, moments: build_moments(logs, w, &entries), ..Self::default() }
    }
}

pub struct CombatLogs {
    pub wow: PathBuf,
    logs: Mutex<HashMap<PathBuf, Log>>,
}

impl CombatLogs {
    pub fn new(wow: PathBuf) -> Self {
        Self { wow, logs: Mutex::new(HashMap::new()) }
    }

    pub fn folder(&self) -> PathBuf {
        let mut found = Vec::new();
        let direct = self.wow.join("Logs");
        if direct.is_dir() {
            found.push(direct);
        }
        if let Ok(entries) = fs::read_dir(&self.wow) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if let Some(s) = name.to_str()
                    && s.starts_with('_')
                    && s.ends_with('_')
                    && s.len() > 2
                {
                    let logs = entry.path().join("Logs");
                    if logs.is_dir() {
                        found.push(logs);
                    }
                }
            }
        }
        found
            .into_iter()
            .max_by_key(|d| {
                fs::metadata(d)
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos())
            })
            .unwrap_or_else(|| self.wow.join("Logs"))
    }

    fn covering_keys(&self, folder: &Path, w: &Window, map: &mut HashMap<PathBuf, Log>) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
        let mut keys = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            let Some(stamp) = name.strip_prefix("WoWCombatLog-").and_then(|s| s.strip_suffix(".txt")) else {
                continue;
            };
            let Some(started) = parse_wow_logfile_stamp(stamp) else { continue };
            let Ok(meta) = fs::metadata(&path) else { continue };
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0.0, |d| d.as_secs_f64());
            if started > w.t1 || mtime < w.t0 {
                continue;
            }
            let log = map.entry(path.clone()).or_insert_with(|| Log::new(Some(path.clone())));
            log.update();
            keys.push(path);
        }
        keys.sort();
        keys
    }

    fn with_logs<T>(&self, folder: &Path, w: &Window, f: impl FnOnce(&[&Log]) -> T) -> T {
        let mut map = self.logs.lock().unwrap();
        let keys = self.covering_keys(folder, w, &mut map);
        let refs: Vec<&Log> = keys.iter().filter_map(|k| map.get(k)).collect();
        f(&refs)
    }

    pub fn find(&self, clock: Clock, dur: f64, query: &Query) -> Vec<FoundPlay> {
        let w = Window::new(clock, dur);
        self.with_logs(&self.folder(), &w, |logs| query.find(logs, &w))
    }

    pub fn gameplay(&self, clock: Clock, dur: f64) -> Option<Map<String, Value>> {
        let w = Window::new(clock, dur);
        let folder = self.folder();
        let data = self.with_logs(&folder, &w, |logs| build_gameplay(logs, &w));
        let parent = folder.parent().unwrap_or(&self.wow);
        enrich(parent, &w.clock, dur, data)
    }

    // The editor only displays named places, moments and optional heat.
    // In particular, avoid scanning Client.log for every recording part.
    pub(in crate::core::games) fn editor_timeline(
        &self,
        clock: Clock,
        dur: f64,
        heat: bool,
    ) -> BuiltTimeline {
        let w = Window::new(clock, dur);
        self.with_logs(&self.folder(), &w, |logs| BuiltTimeline::editor(logs, &w, heat))
    }

    pub fn build(&self, clock: Clock, dur: f64) -> BuiltTimeline {
        let w = Window::new(clock, dur);
        let folder = self.folder();
        let mut built = self.with_logs(&folder, &w, |logs| {
            let mut built = BuiltTimeline::build(logs, &w);
            built.group_spans = build_group(logs, &w);
            built
        });
        for (a, b) in read_loading(&folder, local_year(w.t0)) {
            if let Some((ca, cb)) = w.clip(a, b) {
                let mut m = Map::new();
                m.insert("a".into(), json!(ca));
                m.insert("b".into(), json!(cb));
                m.insert("kind".into(), json!("loading"));
                built.where_spans.push(m);
            }
        }
        built
    }
}

fn read_loading(folder: &Path, year: i32) -> Vec<(f64, f64)> {
    let Ok(raw) = fs::read(folder.join("Client.log")) else { return Vec::new() };
    let text = String::from_utf8_lossy(&raw);
    let mut out = Vec::new();
    let mut start: Option<f64> = None;
    for line in text.lines() {
        let Some(caps) = LOADING_RE.captures(line) else { continue };
        let Ok(month) = caps[1].parse::<u32>() else { continue };
        let Ok(day) = caps[2].parse::<u32>() else { continue };
        let Ok(hour) = caps[3].parse::<u32>() else { continue };
        let Ok(min) = caps[4].parse::<u32>() else { continue };
        let Ok(sec_f) = caps[5].parse::<f64>() else { continue };
        let Some(base) = local_ymdhms_to_epoch(year, month, day, hour, min, 0) else { continue };
        let at = base + sec_f;
        if &caps[6] == "Enable" {
            start = start.or(Some(at));
        } else if let Some(s) = start.take() {
            out.push((s, at));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn editor_keeps_moments_and_places_without_full_timeline_lanes() {
        let tmp = tempfile::tempdir().unwrap();
        let logs = CombatLogs::new(tmp.path().to_owned());
        let folder = logs.folder();
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("Client.log"),
            "01/15 20:00:02.000 Loading Screen Enable\n01/15 20:00:04.000 Loading Screen Disable\n",
        )
        .unwrap();
        let file = folder.join("WoWCombatLog-011524_200000.txt");
        fs::write(
            &file,
            concat!(
                "01/15/2024 20:00:01.000  ZONE_CHANGE,489,\"Warsong Gulch\",0\n",
                "01/15/2024 20:00:03.000  ENCOUNTER_START,1,\"Guardian\",0\n",
                "01/15/2024 20:00:08.000  ENCOUNTER_END,1,\"Guardian\",0,0,1\n",
            ),
        )
        .unwrap();
        let clock = Clock::simple(local_ymdhms_to_epoch(2024, 1, 15, 20, 0, 0).unwrap());
        let full = logs.build(clock.clone(), 10.0);
        let editor = logs.editor_timeline(clock.clone(), 10.0, true);
        let summary = logs.editor_timeline(clock, 10.0, false);
        assert_eq!(full.boss_spans.len(), 1);
        assert_eq!(full.where_spans[1]["kind"], "loading");
        assert_eq!(editor.where_spans, full.where_spans[..1]);
        assert_eq!(editor.where_spans, summary.where_spans);
        assert!(editor.boss_spans.is_empty());
        assert!(editor.moments.iter().any(|m| m["kind"] == "boss"));
        assert_eq!(editor.moments, full.moments);
        assert_eq!(editor.moments, summary.moments);
        assert_eq!(editor.heat_up, full.heat_up);
        assert_eq!(editor.heat_down.len(), 11);
        assert!(summary.heat_up.is_empty() && summary.heat_down.is_empty());
    }

    #[test]
    fn incremental_log_resumes_after_partial_lines_and_detects_rewrites() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        let mut log = Log::new(Some(file.path().to_owned()));
        writeln!(file, "01/15/2024 20:00:01.000  ZONE_CHANGE,1,A").unwrap();
        write!(file, "01/15/2024 20:00:02.000  ZONE_CHANGE,1,").unwrap();
        log.update();
        assert_eq!(log.zones.len(), 1);
        writeln!(file, "B").unwrap();
        log.update();
        assert_eq!(log.zones.len(), 2);
        assert_eq!(log.zones[1].2, "B");

        fs::write(
            file.path(),
            concat!(
                "01/15/2024 20:00:01.000  ZONE_CHANGE,1,C\n",
                "01/15/2024 20:00:02.000  ZONE_CHANGE,1,D\n",
                "01/15/2024 20:00:03.000  ZONE_CHANGE,1,E\n"
            ),
        )
        .unwrap();
        log.update();
        assert_eq!(log.zones.len(), 3);
        assert_eq!(log.zones[0].2, "C");
    }
}
