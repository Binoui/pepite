use crate::core::{
    clock::Clock,
    time_util::{event_time, round_n},
};
use serde_json::{Map, Value, json};

pub fn bomb_text(state: &str) -> Option<&'static str> {
    match state {
        "planted" => Some("Bomb planted"),
        "defused" => Some("Bomb defused"),
        "exploded" => Some("Bomb exploded"),
        _ => None,
    }
}

struct Span {
    start: f64,
    label: String,
    kind: String,
    end: f64,
}

impl Span {
    fn new(start: f64, label: String, kind: &str) -> Self {
        Self { start, label, kind: kind.to_owned(), end: f64::INFINITY }
    }

    fn is_open(&self) -> bool {
        self.end.is_infinite()
    }

    fn close(&mut self, at: f64) {
        if self.is_open() {
            self.end = at;
        }
    }

    fn clip(&self, clock: &Clock, end: f64) -> Option<Map<String, Value>> {
        let a = self.start.max(clock.start);
        let b = self.end.min(end);
        if a < b {
            let mut m = Map::new();
            m.insert("a".into(), json!(round_n(clock.of_wall(a), 3)));
            m.insert("b".into(), json!(round_n(clock.of_wall(b), 3)));
            m.insert("kind".into(), json!(self.kind));
            m.insert("label".into(), json!(self.label));
            Some(m)
        } else {
            None
        }
    }
}

struct RoundState {
    number: i64,
    span_idx: usize,
    kills: usize,
}

#[derive(Default)]
pub struct Cs2Timeline {
    pub map_spans: Vec<Map<String, Value>>,
    pub round_spans: Vec<Map<String, Value>>,
    pub moments: Vec<Map<String, Value>>,
}

pub fn build(events: &[Value], t0: f64, dur: f64) -> Cs2Timeline {
    let clock = Clock::simple(t0);
    let end = clock.wall(dur);
    let mut maps: Vec<Span> = Vec::new();
    let mut rounds: Vec<Span> = Vec::new();
    let mut moments: Vec<Map<String, Value>> = Vec::new();
    let mut current: Option<RoundState> = None;

    let close_current =
        |current: &mut Option<RoundState>, rounds: &mut [Span], at: f64, result: Option<&str>| {
            if let Some(ref cur) = *current {
                let span = &mut rounds[cur.span_idx];
                if span.is_open() {
                    span.end = at;
                    span.kind = match result {
                        Some("won") => "won".into(),
                        Some("lost") => "lost".into(),
                        _ => "over".into(),
                    };
                }
            }
        };

    for event in events {
        let Some(obj) = event.as_object() else { continue };
        let Some(at) = obj.get("at").and_then(Value::as_f64) else { continue };
        let Some(kind) = obj.get("kind").and_then(Value::as_str) else { continue };
        let mut moment: Option<Map<String, Value>> = None;

        match kind {
            "map" => {
                let name_val = obj.get("name");
                let valid = name_val.is_none()
                    || name_val.is_some_and(Value::is_null)
                    || name_val.is_some_and(Value::is_string);
                if valid {
                    if let Some(last) = maps.last_mut() {
                        last.close(at);
                    }
                    close_current(&mut current, &mut rounds, at, None);
                    current = None;
                    if let Some(name) = name_val.and_then(Value::as_str).filter(|s| !s.is_empty()) {
                        maps.push(Span::new(at, name.to_owned(), "map"));
                    }
                }
            }
            "round" => {
                let number = obj.get("number").and_then(Value::as_i64);
                let phase = obj.get("phase").and_then(Value::as_str);
                match (number, phase) {
                    (Some(num), Some("freezetime" | "live")) if num > 0 => {
                        if let Some(ref cur) = current
                            && cur.number == num
                            && rounds[cur.span_idx].is_open()
                        {
                            continue;
                        }
                        close_current(&mut current, &mut rounds, at, None);
                        let span_idx = rounds.len();
                        rounds.push(Span::new(at, num.to_string(), "open"));
                        current = Some(RoundState { number: num, span_idx, kills: 0 });
                    }
                    (Some(num), Some("over")) => {
                        if let Some(ref cur) = current
                            && cur.number == num
                        {
                            let res = obj.get("result").and_then(Value::as_str);
                            close_current(&mut current, &mut rounds, at, res);
                        }
                    }
                    _ => {}
                }
            }
            "kill" => {
                let weapon = obj.get("weapon").and_then(Value::as_str);
                let headshot = obj.get("headshot").and_then(Value::as_bool);
                let mut m = Map::new();
                m.insert("kind".into(), json!("kill"));
                m.insert("weapon".into(), weapon.map_or(Value::Null, |w| json!(w)));
                m.insert("headshot".into(), headshot.map_or(Value::Null, |h| json!(h)));
                if let Some(ref mut cur) = current {
                    cur.kills += 1;
                    if cur.kills > 1 {
                        m.insert("multi".into(), json!(cur.kills));
                    }
                }
                moment = Some(m);
            }
            "death" => {
                let mut m = Map::new();
                m.insert("kind".into(), json!("death"));
                moment = Some(m);
            }
            "bomb" => {
                if let Some(state) = obj.get("state").and_then(Value::as_str)
                    && bomb_text(state).is_some()
                {
                    let mut m = Map::new();
                    m.insert("kind".into(), json!("bomb"));
                    m.insert("state".into(), json!(state));
                    moment = Some(m);
                }
            }
            _ => {}
        }

        if let Some(mut m) = moment
            && let Some(t) = event_time(clock.of_wall(at), 0.0, dur)
        {
            m.insert("t".into(), json!(t));
            moments.push(m);
        }
    }

    Cs2Timeline {
        map_spans: maps.iter().filter_map(|s| s.clip(&clock, end)).collect(),
        round_spans: rounds.iter().filter_map(|s| s.clip(&clock, end)).collect(),
        moments,
    }
}
