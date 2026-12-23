pub mod collect;
pub mod timeline;

use serde_json::{Map, Value};
use timeline::bomb_text;

pub fn format_moment(m: &Map<String, Value>) -> String {
    let kind = m.get("kind").and_then(Value::as_str).unwrap_or("");
    match kind {
        "kill" => {
            let mut text = match m.get("multi").and_then(Value::as_u64) {
                Some(5) => "Ace".to_owned(),
                Some(n) => format!("{n} kills"),
                None => "Kill".to_owned(),
            };
            if let Some(weapon) = m.get("weapon").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                let clean = weapon.strip_prefix("weapon_").unwrap_or(weapon).replace('_', " ").to_uppercase();
                text.push_str(" · ");
                text.push_str(&clean);
            }
            if m.get("headshot").and_then(Value::as_bool) == Some(true) {
                text.push_str(" · Headshot");
            }
            text
        }
        "death" => "You died".into(),
        "bomb" => m.get("state").and_then(Value::as_str).and_then(bomb_text).unwrap_or("Bomb event").into(),
        "tag" => "Your tag".into(),
        _ => kind.to_owned(),
    }
}
