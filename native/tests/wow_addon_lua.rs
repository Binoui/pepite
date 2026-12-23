use pepite_core::core::{clock::Clock, games::wow::addon::enrich};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const START: f64 = 1_797_800_000.0;
const SAVE: &str = r#"PepiteRun = 2
PepiteEvents = {
    "1|1797800000|1|1|125|Ember|1|Durotar|tag|privé%7C%22%5C%25", -- [1]
    "1|1797800000|1|2|125|Ember|1|Durotar|tag|", -- [2]
    "1|1797800000|1|3|1500|Ember|1|Durotar|duel_win|Ember|Ash", -- [3]
    "1|1797800000|1|4|3000|Ember|1|Durotar|duel_win|Ash|Ember", -- [4]
    "1|1797800000|1|5|9000|Ember|489|Warsong Gulch|flag_capture|Ash|Alliance", -- [5]
    "1|1797800000|1|6|9000|Ember|489|Warsong Gulch|score_change|Horde|1|2", -- [6]
    "1|1797800000|1|7|20000|Ember|489|Warsong Gulch|match|15000|win|2|1|8|7123|", -- [7]
    "1|1797800040|2|1|0|Ember|489|Warsong Gulch|tag|", -- [8]
}
"#;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn write_sv(folder: &Path, text: &str, account: &str) -> PathBuf {
    let path = folder.join("WTF/Account").join(account).join("SavedVariables/Pepite.lua");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn check_game(folder: &Path) {
    let duel = enrich(folder, &Clock::simple(START + 0.125), 4.875, None).expect("duel missing");
    assert_eq!(duel["player"], "Ember");
    assert_eq!(
        duel["context"],
        json!({"zone": "Durotar", "zone_id": 1, "activity": "duel", "players": {"Ash": {}, "Ember": {}}})
    );
    assert_eq!(duel["sources"]["addon"]["kind"], "addon");
    let evs = duel["events"].as_array().unwrap();
    assert_eq!(evs.len(), 4);
    assert_eq!(evs[0]["type"], "tag");
    assert_eq!(evs[1]["type"], "tag");
    assert_eq!(evs[0]["t"], 0.0);
    assert_eq!(evs[1]["t"], 0.0);
    assert_ne!(evs[0]["id"], evs[1]["id"]);
    assert_eq!(evs[2]["type"], "duel_win");
    assert_eq!(evs[2]["actor"], "Ember");
    assert_eq!(evs[2]["target"], "Ash");
    assert!((evs[2]["t"].as_f64().unwrap() - 1.375).abs() < 1e-6);
    assert_eq!(evs[3]["actor"], "Ash");
    assert_eq!(evs[3]["target"], "Ember");
    let serialized = Value::Object(duel.clone()).to_string();
    assert!(!serialized.contains("privé") && !serialized.contains("Private"));
    assert!(enrich(folder, &Clock::simple(START), 0.125, None).is_none());

    let m = enrich(folder, &Clock::simple(START + 5.0), 5.0, None).expect("match missing");
    assert_eq!(
        m["context"]["match"],
        json!({"result": "win", "source": "addon", "deaths": 1, "killing_blows": 2, "honorable_kills": 8, "damage": 7123})
    );
    let mevs = m["events"].as_array().unwrap();
    assert_eq!(mevs.len(), 2);
    assert_eq!(mevs[0]["type"], "flag_capture");
    assert_eq!(mevs[0]["actor"], "Ash");
    assert_eq!(mevs[0]["flag"], "Alliance");
    assert_eq!(mevs[0]["t"], 4.0);
    assert_eq!(mevs[1]["type"], "score_change");
    assert_eq!(mevs[1]["team"], "Horde");
    assert_eq!(mevs[1]["before"], 1);
    assert_eq!(mevs[1]["after"], 2);
    assert!(mevs[1].get("actor").is_none());
    assert_eq!(mevs[1]["t"], 4.0);

    let tail = enrich(folder, &Clock::simple(START + 19.0), 1.0, None).unwrap();
    assert!(tail["events"].as_array().unwrap().is_empty());
    assert!(enrich(folder, &Clock::simple(START + 20.0), 20.0, None).is_none());
    let run2 = enrich(folder, &Clock::simple(START + 40.0), 1.0, None).unwrap();
    let tag = &run2["events"].as_array().unwrap()[0];
    assert_ne!(tag["id"], evs[0]["id"]);
}

#[test]
fn lua_51_addon_round_trip() {
    let lua_out =
        Command::new("lua5.1").arg(repo_root().join("tests/wow_addon.lua")).current_dir(repo_root()).output();
    let Ok(out) = lua_out else { return };
    assert!(out.status.success(), "lua5.1 failed: {}", String::from_utf8_lossy(&out.stderr));
    let tmp = tempfile::tempdir().unwrap();
    write_sv(tmp.path(), &String::from_utf8(out.stdout).unwrap(), "Private");
    check_game(tmp.path());
}

#[test]
fn addon_only_and_late_reload_merge() {
    let tmp = tempfile::tempdir().unwrap();
    write_sv(tmp.path(), SAVE, "Private");
    check_game(tmp.path());

    let tmp2 = tempfile::tempdir().unwrap();
    let base_log: Map<String, Value> = serde_json::from_value(json!({
        "player": "Ember",
        "context": {"players": {"Ember": {"class": "Mage"}}, "zone_id": 489},
        "sources": {"log": {"kind": "combat_log"}},
        "states": [],
        "events": [{"t": 9.0, "id": "log1"}, {"t": 10.0, "id": "log2"}]
    }))
    .unwrap();

    let unchanged = enrich(tmp2.path(), &Clock::simple(START), 12.0, Some(base_log.clone())).unwrap();
    assert!(unchanged["sources"].get("addon").is_none());

    write_sv(tmp2.path(), &SAVE.replace("Ember", "Someone"), "Other");
    assert_eq!(enrich(tmp2.path(), &Clock::simple(START), 12.0, None).unwrap()["player"], "Someone");
    let still_log = enrich(tmp2.path(), &Clock::simple(START), 12.0, Some(base_log.clone())).unwrap();
    assert_eq!(still_log["events"].as_array().unwrap().len(), 2);

    write_sv(tmp2.path(), SAVE, "Private");
    assert!(enrich(tmp2.path(), &Clock::simple(START), 12.0, None).is_none());
    let merged = enrich(tmp2.path(), &Clock::simple(START), 12.0, Some(base_log)).unwrap();
    assert_eq!(merged["context"]["players"], json!({"Ember": {"class": "Mage"}, "Ash": {}}));
    assert_eq!(merged["context"]["zone"], "Warsong Gulch");
    assert_eq!(merged["context"]["match"]["result"], "win");
    let ids: Vec<String> =
        merged["events"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap().to_owned()).collect();
    assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 4);
    assert_eq!(ids[0], "log1");
    assert_eq!(ids[3], "log2");

    // Idempotent second enrich
    let merged_again = enrich(tmp2.path(), &Clock::simple(START), 12.0, Some(merged)).unwrap();
    let ids2: Vec<String> = merged_again["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids2, ids);
}

#[test]
fn safe_saved_variables_subset_and_ambiguous_match() {
    let tmp = tempfile::tempdir().unwrap();
    let text = "\u{feff}PepiteEvents =\n{\n\
        print(\"never execute\")\n\
        \"2|1797800000|1|1|0|Étoile|0|Forêt|tag|new version\",\n\
        \"1|1797800000|1|2|0|Étoile|0|Forêt|duel_win|Ash|Snow\",\n\
        \"1|1797800000|1|3|0|Étoile|0|Forêt|duel_win|Étoile|Player-123\",\n\
        \"1|1797800000|1|4|NaN|Étoile|0|Forêt|tag|\",\n\
        \"1|1797800000|1|5|0|Étoile|0|Forêt|flag_capture|Ash|Horde\",\n\
        \"1|1797800000|1|6|0|Étoile|489|Warsong Gulch|score_change|Alliance|0|0\",\n\
        \"1|1797800000|1|7|55|Étoile|489|Warsong Gulch|match|500|win|9|1|||\",\n\
        [8] = \"1|1797800000|1|8|125|Étoile|0|Forêt|tag|secret\",\n\
        \"1|1797800000|1|8|125|Étoile|0|Forêt|tag|secret\",\n\
    }\n\
    OtherAddon = {\n\
        \"1|1797800000|1|9|125|Étoile|0|Forêt|tag|\",\n\
    }\n";
    let path = write_sv(tmp.path(), &text.replace('\n', "\r\n"), "Private");
    let res = enrich(tmp.path(), &Clock::simple(START), 5.0, None).unwrap();
    assert_eq!(res["player"], "Étoile");
    assert_eq!(res["context"]["zone_id"], 0);
    let types: Vec<&str> =
        res["events"].as_array().unwrap().iter().map(|e| e["type"].as_str().unwrap()).collect();
    assert_eq!(types, vec!["tag"]);
    assert!(!Value::Object(res).to_string().contains("secret"));

    fs::write(&path, b"\xff").unwrap();
    assert!(enrich(tmp.path(), &Clock::simple(START), 5.0, None).is_none());

    let tmp3 = tempfile::tempdir().unwrap();
    write_sv(
        tmp3.path(),
        "PepiteEvents = {\n\
        \"1|1797800000|1|1|9000|Ember|489|Warsong Gulch|score_change|Horde|0|1\",\n\
        \"1|1797800000|1|2|20000|Ember|489|Warsong Gulch|match|15000|loss|0|1|||\",\n\
        \"1|1797800000|1|3|40000|Ember|489|Warsong Gulch|match|15000|win|0|1|||\",\n\
        }\n",
        "Private",
    );
    let data = enrich(tmp3.path(), &Clock::simple(START), 50.0, None).unwrap();
    assert!(data["context"].get("match").is_none());
    assert_eq!(data["events"].as_array().unwrap()[0]["type"], "score_change");
    assert!(enrich(tmp3.path(), &Clock::simple(START + 22.0), 1.0, None).is_none());
    assert_eq!(
        enrich(tmp3.path(), &Clock::simple(START + 10.0), 1.0, None).unwrap()["context"]["match"]["result"],
        "loss"
    );
}
