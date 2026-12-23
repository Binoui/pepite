pub mod addon;
pub mod finder;
pub mod gameplay;
pub mod parse;
pub mod sync;
pub mod timeline;

use serde_json::{Map, Value};

pub fn multi_label(n: usize) -> String {
    match n {
        2 => "Double kill".into(),
        3 => "Triple kill".into(),
        4 => "Quadra kill".into(),
        5 => "Penta kill".into(),
        k => format!("{k} kills"),
    }
}

pub fn short_zone(name: &str) -> &str {
    match name {
        "Alterac Valley" => "AV",
        "Warsong Gulch" => "WSG",
        "Arathi Basin" => "AB",
        "Eye of the Storm" => "EotS",
        _ => name,
    }
}

pub fn expand_short_zone(short: &str) -> Option<&'static str> {
    match short {
        "av" => Some("alterac valley"),
        "wsg" => Some("warsong gulch"),
        "ab" => Some("arathi basin"),
        "eots" => Some("eye of the storm"),
        _ => None,
    }
}

fn format_num(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        out.push('-');
    }
    out.chars().rev().collect()
}

pub fn format_moment(m: &Map<String, Value>) -> String {
    let kind = m.get("kind").and_then(Value::as_str).unwrap_or("");
    let who = m.get("who").and_then(Value::as_str).unwrap_or("");
    match kind {
        "kill" => {
            if let Some(multi) = m.get("multi").and_then(Value::as_u64) {
                format!("{}: {who}", multi_label(multi as usize))
            } else {
                format!("Killed {who}")
            }
        }
        "death" => "You died".into(),
        "big" => {
            let amt = m.get("amount").and_then(Value::as_i64).unwrap_or(0);
            format!("Big hit: {who} {}", format_num(amt))
        }
        "interrupt" => {
            let spell = m.get("spell").and_then(Value::as_str).unwrap_or("");
            format!("Interrupted {who}'s {spell}")
        }
        "tag" => "Your tag".into(),
        "hk" => format!("Honor kill: {who}"),
        "mob" => format!("Killed {who}"),
        "boss" => format!("Boss down: {who}"),
        "zone" => format!("Entered {who}"),
        _ => kind.to_owned(),
    }
}
