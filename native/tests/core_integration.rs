use pepite_core::core::{
    Desk, clip_format,
    config::Config,
    ffmpeg::Mode,
    gameplay,
    games::wow::{addon::enrich, finder::Query, sync::Snapshot},
    hash::sha256_hex,
    montage::Cut,
    time_util::{format_local_session_stamp, parse_session_stamp},
};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn has_ffmpeg() -> bool {
    Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success())
        && Command::new("ffprobe").arg("-version").output().is_ok_and(|o| o.status.success())
}

fn test_desk(tmp: &Path) -> std::sync::Arc<Desk> {
    let sessions = tmp.join("sessions");
    let inbox = tmp.join("inbox");
    let wow = tmp.join("wow");
    fs::create_dir_all(&sessions).unwrap();
    fs::create_dir_all(wow.join("Logs")).unwrap();
    let mut env = HashMap::new();
    env.insert("PEPITE_DIR".into(), sessions.to_string_lossy().into_owned());
    env.insert("PEPITE_INBOX".into(), inbox.to_string_lossy().into_owned());
    env.insert("PEPITE_WOW".into(), wow.to_string_lossy().into_owned());
    env.insert("PEPITE_CAP_GB".into(), "120".into());
    env.insert("PEPITE_T3_PROJECT".into(), String::new());
    Desk::new(Config::from_map(&env).unwrap())
}

fn make_test_mp4(path: &Path, seconds: u32) {
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440",
            "-t",
            &seconds.to_string(),
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "30",
            "-keyint_min",
            "30",
            "-sc_threshold",
            "0",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
        ])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success(), "ffmpeg failed creating test mp4");
}

fn make_test_hls(dir: &Path, seconds: u32) {
    fs::create_dir_all(dir).unwrap();
    let status = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440",
            "-t",
            &seconds.to_string(),
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "30",
            "-keyint_min",
            "30",
            "-sc_threshold",
            "0",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-f",
            "hls",
            "-hls_time",
            "6",
            "-hls_list_size",
            "0",
            "-hls_playlist_type",
            "event",
            "-hls_segment_type",
            "fmp4",
            "-hls_fmp4_init_filename",
            "init.mp4",
            "-hls_segment_filename",
        ])
        .arg(dir.join("seg%05d.m4s"))
        .arg(dir.join("index.m3u8"))
        .status()
        .unwrap();
    assert!(status.success(), "ffmpeg failed creating test hls");
}

#[test]
fn wow_v22_snapshot_roundtrip_and_finder() {
    let raw = fs::read(repo_root().join("tests/fixtures/wow-v22.txt")).unwrap();
    let snap = Snapshot::parse_bytes(&raw).unwrap();
    let choices = snap.choices();
    let ash = choices.iter().find(|c| c.text.contains("Ash")).expect("Ash kill missing");

    // Round-trip through JSON
    let encoded = snap.to_json();
    let restored = Snapshot::restore(&encoded).unwrap();
    assert_eq!(restored.moments.len(), snap.moments.len());
    assert_eq!(restored.zones, snap.zones);

    let pair = restored.match_frame(ash.index, 2.5, 20.0, None).unwrap();
    let built = pair.build(0.0, 20.0);
    let kill_names: Vec<&str> = built
        .moments
        .iter()
        .filter(|m| m.get("kind").and_then(Value::as_str) == Some("kill"))
        .filter_map(|m| m.get("who").and_then(Value::as_str))
        .collect();
    assert_eq!(kill_names, vec!["Ash", "Ember"]);

    // Finder: double kill & interrupt on wow-v22.txt
    let q_double = Query { action: "double".into(), ..Default::default() }.normalized().unwrap();
    let doubles = pair.find(0.0, 20.0, &q_double);
    assert_eq!(doubles.len(), 1);
    assert!(doubles[0].reason.contains("Double kill"));

    let q_kick = Query { action: "interrupt".into(), spell: "Holy Light".into(), ..Default::default() }
        .normalized()
        .unwrap();
    let kicks = pair.find(0.0, 20.0, &q_kick);
    assert_eq!(kicks.len(), 1);
    assert!(kicks[0].reason.contains("Gale"));

    // Gameplay evidence includes killing blows
    let gp = pair.gameplay(0.0, 20.0).expect("gameplay missing");
    let kbs: Vec<&str> = gp["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["type"] == "killing_blow")
        .filter_map(|e| e["target"].as_str())
        .collect();
    assert_eq!(kbs, vec!["Ash", "Ember"]);
}

#[test]
fn clip_format_validates_official_spec_fixtures() {
    for name in ["duel.pepite.json", "carry.pepite.json"] {
        let path = repo_root().join("docs/clip-format").join(name);
        let val: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let obj = val.as_object().unwrap();
        let anchors = clip_format::index(obj).unwrap_or_else(|e| panic!("{name}: {e}"));
        let lines = clip_format::read(obj).unwrap();
        assert!(!lines.is_empty(), "{name}: empty read output");
        let dur = obj["media"]["duration"].as_f64().unwrap();
        let sum = clip_format::summary(obj, &anchors, 0.0, dur);
        assert!(sum.len() >= 2, "{name}: summary too short");
    }
}

#[test]
fn addon_saved_variables_enriches_gameplay() {
    let tmp = tempfile::tempdir().unwrap();
    let sv = tmp.path().join("WTF/Account/TEST/SavedVariables");
    fs::create_dir_all(&sv).unwrap();
    let anchor = 1_760_000_000i64;
    let lua =
        format!("PepiteEvents = {{\n    \"1|{anchor}|1|1|2000|Nova|1|Durotar|duel_win|Nova|Rival\",\n}}\n");
    fs::write(sv.join("Pepite.lua"), lua).unwrap();
    let clock = pepite_core::core::clock::Clock::simple(anchor as f64);
    let data = enrich(tmp.path(), &clock, 10.0, None).expect("addon enrichment failed");
    assert_eq!(data["player"], "Nova");
    let events = data["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["type"], "duel_win");
    assert_eq!(events[0]["target"], "Rival");
    assert!((events[0]["t"].as_f64().unwrap() - 2.0).abs() < 1e-3);
}

#[test]
fn cs2_events_build_timeline_and_summary() {
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let name = "2026-11-20_20-00-00";
    let t0 = parse_session_stamp(name).unwrap();
    let sdir = tmp.path().join("sessions").join(name);
    fs::create_dir_all(&sdir).unwrap();
    fs::write(sdir.join("game"), "cs2\n").unwrap();
    fs::write(sdir.join("init.mp4"), b"init").unwrap();
    fs::write(sdir.join("seg00000.m4s"), b"seg").unwrap();
    fs::write(
        sdir.join("index.m3u8"),
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXTINF:20.0,\nseg00000.m4s\n#EXT-X-ENDLIST\n",
    )
    .unwrap();
    let events = [
        json!({"at": t0, "kind": "map", "name": "de_mirage"}),
        json!({"at": t0 + 1.0, "kind": "round", "number": 1, "phase": "live"}),
        json!({"at": t0 + 4.0, "kind": "kill", "weapon": "weapon_ak47", "headshot": true}),
        json!({"at": t0 + 6.0, "kind": "kill", "weapon": "weapon_ak47", "headshot": false}),
        json!({"at": t0 + 8.0, "kind": "bomb", "state": "planted"}),
        json!({"at": t0 + 12.0, "kind": "round", "number": 1, "phase": "over", "result": "won"}),
    ];
    let mut jsonl = String::new();
    for e in &events {
        jsonl.push_str(&serde_json::to_string(e).unwrap());
        jsonl.push('\n');
    }
    fs::write(sdir.join("events.jsonl"), jsonl).unwrap();

    let state = desk.state();
    assert_eq!(state.sessions.len(), 1);
    assert_eq!(state.sessions[0].game_id, "cs2");
    assert_eq!(state.sessions[0].parts[0].summary.places[0].name, "de_mirage");

    let tl = desk.timeline(name, 0).unwrap();
    assert_eq!(tl.moments.len(), 3);
    assert_eq!(tl.moments[0].text, "Kill · AK47 · Headshot");
    assert_eq!(tl.moments[1].text, "2 kills · AK47");
    assert_eq!(tl.moments[2].text, "Bomb planted");
    assert_eq!(tl.zones[0].label, "de_mirage");
}

#[test]
fn timestamped_original_survives_import_export_rotation_and_removal() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let original = desk.store.root.join("2025-01-02_03-04-05.mp4");
    make_test_mp4(&original, 3);
    let checksum = sha256_hex(&fs::read(&original).unwrap());
    let name = desk.import_video(&original).unwrap();
    let copy = desk.imports.get(&name).unwrap().path;
    let clip = desk.export(&name, 0, 0.5, 2.5, "clip", "", Mode::Exact).unwrap();
    let export = desk.clip_path(clip["file"].as_str().unwrap()).unwrap();

    let captured = desk.store.begin("wow").unwrap();
    make_test_hls(&captured.path, 2);
    desk.store.end();
    assert_eq!(desk.store.prune(0), [captured.name]);
    assert!(!captured.path.exists());
    assert_eq!(sha256_hex(&fs::read(&copy).unwrap()), checksum);
    assert_eq!(sha256_hex(&fs::read(&original).unwrap()), checksum);
    desk.remove_import(&name).unwrap();
    assert!(!copy.exists());
    assert_eq!(sha256_hex(&fs::read(&original).unwrap()), checksum);
    assert!(export.is_file());
    let row = desk.state().sessions.into_iter().find(|r| r.name == "2025-01-02_03-04-05.mp4").unwrap();
    assert_eq!(row.size, fs::metadata(original).unwrap().len());
    assert_eq!(row.room, None);
}

#[test]
fn end_to_end_import_sync_export_studio_render_and_handoff() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());

    // 1. Import an MP4, attach wow-v22.txt, adjust sync, export Exact & Fast clips
    let src_mp4 = tmp.path().join("raid-night.mp4");
    make_test_mp4(&src_mp4, 16);
    let import_name = desk.import_video(&src_mp4).unwrap();
    assert!(import_name.ends_with(".mp4"));

    let log_path = repo_root().join("tests/fixtures/wow-v22.txt");
    let preview = desk.preview_log(&import_name, &log_path).unwrap();
    let ash = preview.anchors.iter().find(|a| a.text.contains("Ash")).unwrap();
    let log_bytes = fs::read(&log_path).unwrap();
    desk.attach_log(&import_name, &log_bytes, &preview.sha256, ash.index, 2.5, "none").unwrap();

    let state = desk.state();
    let rec = state.sessions.iter().find(|s| s.name == import_name).unwrap();
    assert_eq!(rec.game_id, "wow");
    let rev = rec.sync.as_ref().unwrap().revision.clone();

    // Adjust log slightly and verify revision changes
    desk.adjust_log(&import_name, &rev, 2.6).unwrap();
    let rec2 = desk.state().sessions.into_iter().find(|s| s.name == import_name).unwrap();
    assert_ne!(rec2.sync.as_ref().unwrap().revision, rev);
    assert!((rec2.sync.as_ref().unwrap().video_t - 2.6).abs() < 1e-6);

    // Export exact clip + fast clip
    let exact_meta = desk.export(&import_name, 0, 2.0, 12.0, "Ash kill", "Ash double", Mode::Exact).unwrap();
    let exact_file = exact_meta["file"].as_str().unwrap().to_owned();
    let exact_path = desk.clip_path(&exact_file).unwrap();
    assert!(exact_path.is_file());
    let comp = gameplay::for_edit(&exact_path).expect("WoW companion missing");
    assert!(!comp.summary(0.0, None).is_empty());

    let (p_start, p_end) = desk.preview(&import_name, 0, 2.0, 12.0).unwrap();
    assert!(p_end > p_start);
    let fast_meta = desk.export(&import_name, 0, 2.0, 12.0, "Fast cut", "Fast cut", Mode::Fast).unwrap();
    let fast_file = fast_meta["file"].as_str().unwrap().to_owned();

    // 2. Studio: save project, render montage, prepare prompt, record copy handoff
    let cuts = vec![
        Cut { file: exact_file.clone(), start: 0.0, end: 2.0 },
        Cut { file: fast_file.clone(), start: 0.0, end: 2.0 },
    ];
    let project =
        desk.save_montage(None, None, "Arena Edit", "short", Some("Keep it tight."), &cuts).unwrap();
    assert_eq!(project.rev, 1);
    assert_eq!(project.format, "short");

    let rendered = desk.render_montage(&project.id, project.rev).unwrap();
    assert!(desk.studio.render_path(&project.id, &rendered).unwrap().is_file());

    let prepared = desk.prepare_prompt(&project.id, project.rev).unwrap();
    assert!(prepared.prompt.contains("gameplay"));
    assert!(prepared.prompt.contains("Keep it tight."));
    let receipt =
        desk.record_handoff(&prepared.id, prepared.rev, &prepared.version, &prepared.token, "copy").unwrap();
    assert_eq!(receipt.action, "Copied");
    // Re-recording the same version must fail
    assert!(
        desk.record_handoff(&prepared.id, prepared.rev, &prepared.version, &prepared.token, "copy").is_err()
    );

    // 3. HLS session: split playlist, keep, unkeep
    let hls_name = format_local_session_stamp(1_760_000_000);
    let hls_dir = tmp.path().join("sessions").join(&hls_name);
    make_test_hls(&hls_dir, 12);
    fs::write(hls_dir.join("splits"), "1\n").unwrap();
    let media_p1 = desk.media_path(&hls_name, 1).unwrap();
    assert!(media_p1.is_file());
    let (kept_name, kept_dur) = desk.keep(&hls_name, 1, 0.5, 4.0).unwrap();
    assert!(kept_dur > 0.0);
    assert!(tmp.path().join("sessions").join(&kept_name).join("keep").is_file());
    assert!(!desk.unkeep(&kept_name).unwrap());

    // 4. Detach log & remove import
    let latest_rev = rec2.sync.unwrap().revision;
    desk.detach_log(&import_name, &latest_rev).unwrap();
    let rec3 = desk.state().sessions.into_iter().find(|s| s.name == import_name).unwrap();
    assert!(rec3.sync.is_none());
    desk.remove_import(&import_name).unwrap();
    assert!(desk.session(&import_name).is_err());
}

#[allow(dead_code)]
fn _assert_map(_: Map<String, Value>) {}
