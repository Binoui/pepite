mod common;

use common::{has_ffmpeg, make_test_hls, test_desk};
use pepite_core::core::{
    clip_format,
    ffmpeg::Mode,
    gameplay,
    games::wow::{addon::enrich, finder::Query, sync::Snapshot},
    hash::sha256_hex,
    montage::Cut,
    time_util::{format_local_session_stamp, parse_session_stamp},
};
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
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

#[test]
fn missing_import_stays_in_library_without_exposing_missing_media() {
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let stem = "2024-01-15_20-00-00_0123456789abcdef0123456789abcdef";
    let folder = desk.imports.root.join(stem);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("metadata.json"), r#"{"label":"Raid night.mkv"}"#).unwrap();
    let name = format!("{stem}.mp4");
    let state = desk.state();
    assert_eq!(state.sessions.len(), 1);
    let row = &state.sessions[0];
    assert_eq!(row.name, name);
    assert_eq!(row.label.as_deref(), Some("Raid night.mkv"));
    assert!(row.imported);
    assert_eq!(row.size, 0);
    assert!(desk.media_path(&name, 0).is_err());
    assert!(desk.thumbnail_bytes(&name, 0).is_err());
    assert!(desk.export(&name, 0, 0.0, 2.0, "test", "", Mode::Exact).is_err());
    desk.remove_import(&name).unwrap();
    assert!(!folder.exists());
}

fn remux(input: &Path, output: &Path, options: &[&str]) {
    let result = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(input)
        .args(["-c", "copy"])
        .args(options)
        .arg(output)
        .output()
        .unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}

fn packet_hashes(path: &Path, stream: &str) -> Vec<String> {
    let result = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", stream, "-show_data_hash", "sha256"])
        .args(["-show_entries", "packet=data_hash", "-of", "json"])
        .arg(path)
        .output()
        .unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let info: Value = serde_json::from_slice(&result.stdout).unwrap();
    info["packets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|packet| packet["data_hash"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn same_name_relink_preserves_sync_clips_and_project_across_restart_and_rotation() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let original = tmp.path().join("Raid night.mp4");
    let other = desk.cfg.sessions.join("Raid night.mp4");
    make_test_mp4(&original, 16);
    remux(&original, &other, &["-metadata", "title=Another night"]);
    let expected = fs::read(&original).unwrap();
    let sibling = fs::read(&other).unwrap();
    assert_ne!(expected, sibling);
    let (a, b) = std::thread::scope(|s| {
        let a = s.spawn(|| desk.import_video(&original).unwrap());
        let b = desk.import_video(&other).unwrap();
        (a.join().unwrap(), b)
    });
    assert_ne!(a, b);
    let managed = desk.media_path(&a, 0).unwrap();
    let folder = managed.parent().unwrap();
    let log = repo_root().join("tests/fixtures/wow-v22.txt");
    let preview = desk.preview_log(&a, &log).unwrap();
    let ash = preview.anchors.iter().find(|c| c.text.contains("Ash")).unwrap();
    desk.attach_log(&a, &fs::read(&log).unwrap(), &preview.sha256, ash.index, 2.5, "none").unwrap();
    let meta = desk.export(&a, 0, 1.0, 11.0, "play", "", Mode::Exact).unwrap();
    let file = meta["file"].as_str().unwrap();
    let clip = desk.clip_path(file).unwrap();
    let cuts = [Cut { file: file.into(), start: 0.0, end: 2.0 }];
    let project = desk.save_montage(None, None, "Raid", "short", None, &cuts).unwrap();
    let files = [
        folder.join("sync.json"),
        folder.join("metadata.json"),
        clip.clone(),
        clip.with_extension("json"),
        clip.with_extension("pepite.json"),
        desk.studio.root.join(&project.id).join("project.json"),
    ];
    let saved = files.each_ref().map(|f| fs::read(f).unwrap());

    let moved = tmp.path().join("moved.mp4");
    fs::rename(&original, &moved).unwrap();
    assert_eq!(fs::read(&managed).unwrap(), expected);
    fs::remove_file(&managed).unwrap();
    drop(desk);

    let desk = test_desk(tmp.path());
    let state = desk.state();
    assert_eq!(state.sessions.len(), 2);
    assert!(state.sessions.iter().all(|row| row.label.as_deref() == Some("Raid night.mp4")));
    let missing = state.sessions.iter().find(|row| row.name == a).unwrap();
    assert_eq!(missing.missing, Some(pepite_core::core::imports::MissingMedia::ChecksumAvailable));
    assert!(desk.relink_import(&a, &other).unwrap_err().to_string().contains("doesn't match"));
    assert!(desk.relink_import(&b, &moved).is_err());
    assert!(!managed.exists());
    assert_eq!(fs::read(desk.media_path(&b, 0).unwrap()).unwrap(), sibling);
    assert_eq!(files.each_ref().map(|f| fs::read(f).unwrap()), saved);

    std::thread::scope(|s| {
        let a1 = s.spawn(|| desk.relink_import(&a, &moved));
        let a2 = desk.relink_import(&a, &moved);
        assert_ne!(a1.join().unwrap().is_ok(), a2.is_ok());
    });
    assert_eq!(fs::read_dir(&desk.imports.root).unwrap().count(), 2);
    assert_eq!(fs::read(&managed).unwrap(), expected);
    drop(desk);

    let desk = test_desk(tmp.path());
    let state = desk.state();
    assert!(state.sessions.iter().all(|row| row.missing.is_none()));
    assert_eq!(state.projects[0].id, project.id);
    assert_eq!(state.projects[0].clips, [file]);
    assert_eq!(state.clips[0]["session"], a);
    let again = desk.export(&a, 0, 1.0, 11.0, "again", "", Mode::Exact).unwrap();
    assert_eq!(meta["events"][0]["who"], "Ash");
    assert_eq!(again["events"], meta["events"]);

    let disposable = desk.store.begin("wow").unwrap();
    fs::write(disposable.path.join("index.m3u8"), "#EXTM3U\n#EXTINF:6,\nseg00000.m4s\n#EXT-X-ENDLIST\n")
        .unwrap();
    fs::write(disposable.path.join("init.mp4"), b"init").unwrap();
    fs::write(disposable.path.join("seg00000.m4s"), b"data").unwrap();
    desk.store.end();
    assert_eq!(desk.store.prune(0), [disposable.name]);
    assert_eq!(fs::read(&managed).unwrap(), expected);
    desk.remove_import(&a).unwrap();
    assert_eq!(fs::read(desk.media_path(&b, 0).unwrap()).unwrap(), sibling);
    assert_eq!(fs::read(&moved).unwrap(), expected);
    assert_eq!(fs::read(&other).unwrap(), sibling);
    for (path, data) in files.iter().zip(saved).skip(2) {
        assert_eq!(fs::read(path).unwrap(), data);
    }
}

#[test]
fn mkv_import_and_relink_preserve_packets_for_audio_and_silent_sources() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let video = tmp.path().join("source.mp4");
    make_test_mp4(&video, 2);
    for audio in [false, true] {
        let mkv = tmp.path().join(if audio { "Arena.MKV" } else { "Silent.mkv" });
        remux(&video, &mkv, if audio { &[] } else { &["-an"] });
        let before = fs::read(&mkv).unwrap();
        let name = desk.import_video(&mkv).unwrap();
        let path = desk.media_path(&name, 0).unwrap();
        // A user may rename the managed file in place, then relink from it.
        let moved = path.with_file_name("Moved.mp4");
        fs::rename(&path, &moved).unwrap();
        desk.relink_import(&name, &mkv).unwrap();
        for stream in ["a", "v"] {
            let packets = packet_hashes(&mkv, stream);
            assert_eq!(packets.is_empty(), stream == "a" && !audio);
            assert_eq!(packet_hashes(&moved, stream), packets);
            assert_eq!(packet_hashes(&path, stream), packets);
        }
        fs::remove_file(&path).unwrap();
        desk.relink_import(&name, &moved).unwrap();
        assert_eq!(fs::read(&path).unwrap(), fs::read(&moved).unwrap());
        assert!(!path.with_file_name("source.mkv").exists());
        assert!(!desk.thumbnail_bytes(&name, 0).unwrap().is_empty());
        desk.remove_import(&name).unwrap();
        assert_eq!(fs::read(mkv).unwrap(), before);
        assert!(moved.is_file(), "Remove deleted the file selected for Relink");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        assert!(desk.imports.sessions().is_empty());
    }
}

#[test]
fn unsupported_tracks_and_invalid_inputs_leave_no_staged_imports() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let video = tmp.path().join("source.mp4");
    make_test_mp4(&video, 1);
    let cases: &[&[&str]] = &[
        &["-c:v", "mpeg4"],
        &["-c:a", "mp3"],
        &["-map", "0", "-map", "0:a"],
        &["-map", "0", "-map", "0:v"],
        &["-vn"],
    ];
    for (i, options) in cases.iter().enumerate() {
        let bad = tmp.path().join(format!("unsupported-{i}.mkv"));
        remux(&video, &bad, options);
        let err = desk.import_video(&bad).unwrap_err().to_string();
        assert!(err.contains("H.264") && err.contains("AAC"), "{err}");
        assert!(bad.is_file());
    }
    assert!(desk.imports.add_bytes("broken.mp4", b"not a video").is_err());
    assert!(desk.imports.add_bytes("wrong.mkv", &fs::read(&video).unwrap()).is_err());
    assert!(desk.imports.add_bytes("../video.mp4", b"data").is_err());
    assert_eq!(fs::read_dir(&desk.imports.root).unwrap().count(), 0);
}

#[test]
fn rotation_warning_recognizes_timestamped_sources_and_session_contents() {
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let folder = desk.cfg.sessions.join("2024-01-15_20-00-00");
    fs::create_dir(&folder).unwrap();
    for (file, risk) in [
        (desk.cfg.sessions.join("2024-01-15_20-00-00.mp4"), true),
        (folder.join("source.mkv"), true),
        (desk.cfg.sessions.join("Raid night.mp4"), false),
        (tmp.path().join("2024-01-15_20-00-00.mp4"), false),
    ] {
        fs::write(&file, b"recording").unwrap();
        assert_eq!(desk.in_recorder_session(&file), risk);
    }
}

#[test]
fn legacy_relink_checks_the_saved_sync_before_publishing() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let original = tmp.path().join("old.mp4");
    let short = tmp.path().join("short.mp4");
    make_test_mp4(&original, 12);
    make_test_mp4(&short, 1);
    let name = desk.import_video(&original).unwrap();
    let path = desk.media_path(&name, 0).unwrap();
    let log = repo_root().join("tests/fixtures/wow-v22.txt");
    let preview = desk.preview_log(&name, &log).unwrap();
    desk.attach_log(&name, &fs::read(log).unwrap(), &preview.sha256, 0, 2.5, "none").unwrap();
    let sync_path = path.with_file_name("sync.json");
    let sync = fs::read(&sync_path).unwrap();
    fs::write(path.with_file_name("metadata.json"), r#"{"label":"old.mp4"}"#).unwrap();
    fs::remove_file(&path).unwrap();
    assert_eq!(desk.state().sessions[0].missing, Some(pepite_core::core::imports::MissingMedia::Legacy));
    assert!(desk.relink_import(&name, &short).unwrap_err().to_string().contains("sync"));
    assert!(!path.exists());
    assert_eq!(fs::read_dir(&desk.imports.root).unwrap().count(), 1);
    assert_eq!(fs::read(&sync_path).unwrap(), sync);
    desk.relink_import(&name, &original).unwrap();
    let recording = desk.imports.get(&name).unwrap();
    assert_eq!(recording.label, "old.mp4");
    assert_eq!(recording.sync_info().unwrap().video_t, 2.5);
    assert_eq!(fs::read(sync_path).unwrap(), sync);
}

#[test]
fn wow_sync_rejects_stale_edits_and_reopens_the_adjusted_timeline() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let source = tmp.path().join("raid.mp4");
    make_test_mp4(&source, 16);
    let name = desk.import_video(&source).unwrap();
    let path = desk.media_path(&name, 0).unwrap().with_file_name("sync.json");
    let log = repo_root().join("tests/fixtures/wow-v22.txt");
    let preview = desk.preview_log(&name, &log).unwrap();
    let raw = fs::read(log).unwrap();
    desk.attach_log(&name, &raw, &preview.sha256, 0, 2.0, "none").unwrap();
    let old = desk.state().sessions[0].sync.as_ref().unwrap().revision.clone();
    desk.adjust_log(&name, &old, 2.5).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("Player-1-") && !saved.contains("PARTY_KILL"));
    assert!(desk.detach_log(&name, &old).is_err());
    assert!(desk.adjust_log(&name, &old, 3.0).is_err());
    assert!(desk.attach_log(&name, &raw, &preview.sha256, 0, 3.0, "none").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    drop(desk);

    let reopened = test_desk(tmp.path());
    let timeline = reopened.timeline(&name, 0).unwrap();
    let times: Vec<_> = timeline.moments.iter().map(|m| m.t).collect();
    assert_eq!(times, [2.5, 8.5, 15.5]);
    let state = reopened.state();
    let sync = state.sessions[0].sync.as_ref().unwrap();
    assert_eq!(sync.video_t, 2.5);
    reopened.detach_log(&name, &sync.revision).unwrap();
    assert!(!path.exists());
    assert!(reopened.timeline(&name, 0).unwrap().moments.is_empty());
}

#[test]
fn damaged_wow_sync_allows_manual_export_and_repair() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let source = tmp.path().join("raid.mp4");
    make_test_mp4(&source, 16);
    let name = desk.import_video(&source).unwrap();
    let path = desk.media_path(&name, 0).unwrap().with_file_name("sync.json");
    fs::write(&path, b"{bad").unwrap();
    let state = desk.state();
    assert!(state.sessions[0].sync.is_none());
    assert!(state.sessions[0].sync_error.contains("Choose the log again"));
    let clip = desk.export(&name, 0, 1.0, 4.0, "manual", "", Mode::Exact).unwrap();
    assert_eq!(clip["events"], json!([]));
    let video = desk.clip_path(clip["file"].as_str().unwrap()).unwrap();
    assert!(!video.with_extension("pepite.json").exists());
    assert_eq!(fs::read(&path).unwrap(), b"{bad");

    let log = repo_root().join("tests/fixtures/wow-v22.txt");
    let preview = desk.preview_log(&name, &log).unwrap();
    desk.attach_log(&name, &fs::read(log).unwrap(), &preview.sha256, 0, 2.5, "none").unwrap();
    assert!(desk.state().sessions[0].sync_error.is_empty());
    assert_eq!(desk.timeline(&name, 0).unwrap().moments.len(), 3);
}

#[cfg(unix)]
#[test]
fn symlinked_imports_are_never_relink_or_removal_targets() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let stem = "2024-01-15_20-00-00_0123456789abcdef0123456789abcdef";
    let name = format!("{stem}.mp4");
    let dir = desk.imports.root.join(stem);
    fs::create_dir_all(&dir).unwrap();
    let metadata = dir.join("metadata.json");
    fs::write(&metadata, r#"{"label":"old.mp4"}"#).unwrap();
    let video = dir.join("video.mp4");
    let source = tmp.path().join("source.mp4");
    fs::write(&source, b"original").unwrap();
    for target in [&source, &tmp.path().join("missing")] {
        symlink(target, &video).unwrap();
        assert!(desk.imports.sessions().is_empty());
        assert!(desk.relink_import(&name, &source).is_err());
        assert!(desk.remove_import(&name).is_err());
        assert!(video.is_symlink());
        fs::remove_file(&video).unwrap();
    }
    for path in [&metadata, &dir, &desk.imports.root] {
        let saved = tmp.path().join("elsewhere");
        fs::rename(path, &saved).unwrap();
        symlink(&saved, path).unwrap();
        assert!(desk.imports.sessions().is_empty());
        assert!(desk.relink_import(&name, &source).is_err());
        assert!(desk.remove_import(&name).is_err());
        fs::remove_file(path).unwrap();
        fs::rename(&saved, path).unwrap();
    }
    assert_eq!(fs::read(source).unwrap(), b"original");
}

#[test]
fn finder_paginates_paired_imports_in_date_order_and_skips_missing_media() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let video = tmp.path().join("source.mp4");
    make_test_mp4(&video, 10);
    let snap = Snapshot::parse_bytes(include_bytes!("../../tests/fixtures/wow-v22.txt")).unwrap();
    let sync = serde_json::to_vec(&json!({
        "version": 1, "index": 0, "video_t": 2.5, "revision": "a".repeat(32), "snapshot": snap.to_json()
    }))
    .unwrap();
    let mut expected = Vec::new();
    for day in 1..=15 {
        let stem = format!("2026-11-{day:02}_20-00-00_{day:032x}");
        let folder = desk.imports.root.join(&stem);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("metadata.json"), r#"{"label":"source.mp4"}"#).unwrap();
        fs::write(folder.join("sync.json"), &sync).unwrap();
        if day != 14 {
            fs::hard_link(&video, folder.join("video.mp4")).unwrap();
            expected.push(format!("{stem}.mp4"));
            expected.push(format!("{stem}.mp4"));
        }
    }
    expected.reverse();
    let query = Query { action: "kill".into(), ..Default::default() };
    let first = desk.find(query.clone()).unwrap();
    assert!(first.more);
    assert_eq!(first.results.len(), pepite_core::core::PAGE_SIZE);
    let next = desk.find(Query { offset: first.results.len(), ..query.clone() }).unwrap();
    assert!(!next.more);
    let names: Vec<_> = first.results.into_iter().chain(next.results).map(|p| p.name).collect();
    assert_eq!(names, expected);
    let day = desk.find(Query { date: "2026-11-03".into(), ..query }).unwrap();
    assert_eq!(day.results.len(), 2);
    assert!(day.results.iter().all(|p| p.name.starts_with("2026-11-03")));
    assert_eq!(desk.state().sessions.len(), 15);
}
