mod common;

use common::{has_ffmpeg, make_test_hls, test_desk};
use pepite_core::core::{
    Desk,
    export::clip_events,
    ffmpeg::Mode,
    games::{Timelines, wow::sync::Snapshot},
    time_util::parse_session_stamp,
};
use serde_json::{Value, json};
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

const SESSION: &str = "2024-01-15_20-00-00";
const PLAYER: &str = r#"Player-1-0000000A,"Me-Realm",0x511,0x80000000"#;

fn log(desk: &Desk, entries: &str) -> PathBuf {
    let path = desk.cfg.wow.join("Logs/WoWCombatLog-011524_200000.txt");
    let header = "01/15/2024 20:00:00.0000  COMBAT_LOG_VERSION,22,ADVANCED_LOG_ENABLED,1,BUILD_VERSION,1.60.1,PROJECT_ID,18\n";
    fs::write(&path, format!("{header}{entries}")).unwrap();
    path
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn export(desk: &Desk, name: &str, part: usize, start: f64, end: f64, mode: Mode) -> (PathBuf, Value) {
    let meta = desk.export(name, part, start, end, "play", "local note", mode).unwrap();
    let clip = desk.clip_path(meta["file"].as_str().unwrap()).unwrap();
    let saved = read_json(&clip.with_extension("json"));
    assert_eq!(saved, Value::Object(meta));
    assert_eq!(saved["mode"], mode.as_str());
    assert_eq!(saved["start"], start);
    assert_eq!(saved["end"], end);
    (clip, saved)
}

// Backfill an old inbox entry in a fresh process, with no timeline caches.
fn retag(desk: &Desk, clip: &Path) -> Value {
    let path = clip.with_extension("json");
    let mut meta = read_json(&path);
    meta.as_object_mut().unwrap().remove("events");
    fs::write(&path, serde_json::to_vec(&meta).unwrap()).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_pepite"));
    command
        .arg("retag")
        .env_clear()
        .envs(std::env::vars_os().filter(|(key, _)| key == "TZ" || key == "PATH"))
        .env("PEPITE_DIR", &desk.cfg.sessions)
        .env("PEPITE_INBOX", &desk.cfg.inbox)
        .env("PEPITE_WOW", &desk.cfg.wow);
    let result = run(&mut command);
    assert!(String::from_utf8_lossy(&result).contains(" events"));
    assert!(run(&mut command).is_empty(), "retag should skip populated event lists");
    read_json(&path)
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{actual} differs from {expected} by more than {tolerance}"
    );
}

#[test]
fn adjacent_cuts_share_no_cs2_moments_or_tags() {
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let dir = desk.cfg.sessions.join(SESSION);
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("game"), "cs2\n").unwrap();
    fs::write(
        dir.join("index.m3u8"),
        "#EXTM3U\n#EXTINF:3.1,\nseg00000.m4s\n#EXTINF:2,\nseg00001.m4s\n#EXT-X-ENDLIST\n",
    )
    .unwrap();
    fs::write(dir.join("splits"), "1\n").unwrap();
    for file in ["init.mp4", "seg00000.m4s", "seg00001.m4s"] {
        fs::write(dir.join(file), []).unwrap();
    }
    let zero = parse_session_stamp(SESSION).unwrap();
    let events = [
        json!({"at": zero+1.6, "kind":"kill", "weapon":"ak47", "headshot":true}),
        json!({"at": zero+3.099, "kind":"bomb", "state":"planted"}),
        json!({"at": zero+3.1, "kind":"death"}),
    ];
    fs::write(dir.join("events.jsonl"), events.iter().map(|e| format!("{e}\n")).collect::<String>()).unwrap();
    fs::write(dir.join("tags"), format!("{}\n{}\n{}\n", zero + 1.6, zero + 3.1, zero + 5.1)).unwrap();

    let session = desk.session(SESSION).unwrap();
    let timelines = Timelines::for_game("cs2", &desk.cfg);
    let first = clip_events(&timelines, &session, 1.6, 3.1, 0.0);
    assert_eq!(
        first,
        [
            json!({"kind":"kill", "weapon":"ak47", "headshot":true, "t":0.0}),
            json!({"kind":"tag", "t":0.0}),
            json!({"kind":"bomb", "state":"planted", "t":1.499}),
        ]
    );
    let second = clip_events(&timelines, &session, 3.1, 5.1, 0.0);
    assert_eq!(second, [json!({"kind":"death","t":0.0}), json!({"kind":"tag","t":0.0})]);
    let part = desk.timeline(SESSION, 0).unwrap();
    assert_eq!(part.moments.len(), 2);
    assert_eq!(part.tags, [1.6]);
    assert_eq!(desk.timeline(SESSION, 1).unwrap().tags, [0.0]);
    let row = &desk.state().sessions[0];
    assert_eq!(row.tags, 2);
    assert_eq!(row.parts[1].tags, 1);

    let (kept, _) = desk.keep(SESSION, 0, 1.6, 3.1).unwrap();
    let kept = desk.cfg.sessions.join(kept);
    assert_eq!(fs::read_to_string(kept.join("tags")).unwrap().lines().count(), 1);
    assert_eq!(fs::read_to_string(kept.join("events.jsonl")).unwrap().lines().count(), 2);
}

#[test]
fn wow_transitions_belong_to_the_part_that_starts_at_the_split() {
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let dir = desk.cfg.sessions.join(SESSION);
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("index.m3u8"),
        "#EXTM3U\n#EXTINF:6,\nseg00000.m4s\n#EXTINF:6,\nseg00001.m4s\n#EXTINF:6,\nseg00002.m4s\n#EXT-X-ENDLIST\n",
    )
    .unwrap();
    fs::write(dir.join("splits"), "1\n2\n").unwrap();
    let path = log(
        &desk,
        "01/15/2024 20:00:01.0000  ENCOUNTER_START,1,\"Boss\",1,5\n\
         01/15/2024 20:00:06.0000  ENCOUNTER_END,1,\"Boss\",1,5,1\n\
         01/15/2024 20:00:06.0000  ZONE_CHANGE,489,\"Warsong Gulch\",0\n\
         01/15/2024 20:00:17.0000  ZONE_CHANGE,1,\"Tanaris\",0\n",
    );
    assert!(desk.timeline(SESSION, 0).unwrap().moments.is_empty());
    let second = desk.timeline(SESSION, 1).unwrap();
    let moments: Vec<_> = second.moments.iter().map(|m| (m.kind.as_str(), m.t)).collect();
    assert_eq!(moments, [("boss", 0.0), ("zone", 0.0)]);
    // The same zone extends through the next split without a second entry.
    assert!(desk.timeline(SESSION, 2).unwrap().moments.is_empty());

    // Paired imports persist boss kills as sync anchors. Reloading must not duplicate them.
    let snapshot = Snapshot::parse_bytes(&fs::read(path).unwrap()).unwrap();
    assert_eq!(snapshot.choices().len(), 1);
    let pair = Snapshot::restore(&snapshot.to_json()).unwrap().match_frame(0, 6.0, 18.0, None).unwrap();
    let built = pair.build(0.0, 18.0);
    assert_eq!(built.moments.len(), 2);
    assert_eq!(built.moments[0]["kind"], "boss");
    assert_eq!(built.moments[0]["t"], 6.0);
    assert_eq!(built.moments[1]["kind"], "zone");
}

#[test]
fn split_wow_export_and_retag_rank_all_21_crits_in_the_source_part() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let dir = desk.cfg.sessions.join(SESSION);
    make_test_hls(&dir, 30);
    fs::write(dir.join("splits"), "1\n").unwrap();
    // Model the recorder starting 400 ms after it named the directory.
    let zero = parse_session_stamp(SESSION).unwrap() + 0.4;
    for i in 0..5 {
        let written = zero + 6.0 * (i + 1) as f64;
        fs::File::open(dir.join(format!("seg{i:05}.m4s")))
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs_f64(written))
            .unwrap();
    }
    fs::write(dir.join("tags"), format!("{}\n", zero + 12.5)).unwrap();
    let mut entries = String::new();
    let mut hit = |at: f64, spell: &str, amount: i32| {
        writeln!(
            entries,
            "01/15/2024 20:00:{:07.4}  SPELL_DAMAGE,{PLAYER},Creature-1,\"Target\",0x10A48,0x80000000,\
             116,\"{spell}\",0x10,{amount},{amount},-1,16,0,0,0,1,nil,nil,ST",
            at + 0.4
        )
        .unwrap();
    };
    hit(2.0, "Frostbolt", 9000); // A larger crit belongs to the previous part.
    hit(12.5, "Pyroblast", 4850);
    for i in 0..20 {
        hit(17.0 + f64::from(i) / 4.0, "Frostbolt", 1000 + i);
    }
    hit(30.0, "Frostbolt", 9500); // Exactly at the end must not affect the ranking.
    log(&desk, &entries);
    let source = desk.timeline(SESSION, 1).unwrap();
    assert_eq!(source.moments.len(), 1);
    assert_eq!(source.moments[0].kind, "big");
    assert_eq!(source.moments[0].t, 6.5);

    for (start, end, mode, included) in [
        (1.0, 11.5, Mode::Exact, true),
        (1.0, 21.0, Mode::Exact, true),
        (7.0, 22.0, Mode::Exact, false),
        (1.0, 6.5, Mode::Exact, false),
        (6.5, 11.5, Mode::Exact, true),
        (1.5, 11.5, Mode::Fast, true),
        (1.5, 6.5, Mode::Fast, false),
        (6.5, 11.5, Mode::Fast, true),
    ] {
        let (clip, meta) = export(&desk, SESSION, 1, start, end, mode);
        assert_eq!(meta["session_time"], 6.0 + start);
        let offset = meta["offset"].as_f64().unwrap();
        near(offset, if mode == Mode::Fast { 0.5 } else { 0.0 }, 0.025);
        let events = meta["events"].as_array().unwrap();
        if included {
            assert_eq!(events.len(), 2);
            let t = events[0]["t"].as_f64().unwrap();
            near(t, 6.5 - start + offset, 0.000001);
            assert_eq!(events[0], json!({"kind":"big", "who":"Pyroblast", "amount":4850, "t":t}));
            assert_eq!(events[1], json!({"kind":"tag", "t":t}));
        } else {
            assert!(events.is_empty(), "{start}..{end} {mode:?} retained {events:?}");
        }
        assert_eq!(retag(&desk, &clip), meta);
    }
}

fn run(cmd: &mut Command) -> Vec<u8> {
    let output = cmd.output().unwrap();
    assert!(output.status.success(), "{cmd:?}\n{}", String::from_utf8_lossy(&output.stderr));
    output.stdout
}

fn ffmpeg() -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-nostdin", "-v", "error"]);
    cmd
}

// Encode each frame number in luma. Keyframes are two seconds apart and the
// optional audio switches from silence to a tone at frame 75 (2.5 seconds).
fn numbered_video(path: &Path, audio: bool) {
    let mut cmd = ffmpeg();
    cmd.args(["-f", "lavfi", "-i", "color=black:s=128x72:r=30:d=6"]);
    if audio {
        cmd.args(["-f", "lavfi", "-i", "sine=frequency=600:sample_rate=48000:d=6"]).args([
            "-af",
            "volume=0:enable='lt(t,2.5)'",
            "-c:a",
            "aac",
        ]);
    }
    run(cmd
        .args([
            "-vf",
            "geq=lum='16+N':cb='128':cr='128'",
            "-c:v",
            "libx264",
            "-g",
            "60",
            "-sc_threshold",
            "0",
        ])
        .arg(path));
}

fn frame_numbers(clip: &Path) -> Vec<u8> {
    let pixels = run(ffmpeg().arg("-i").arg(clip).args([
        "-vf",
        "crop=2:2,extractplanes=y",
        "-fps_mode",
        "passthrough",
        "-f",
        "rawvideo",
        "-",
    ]));
    let (frames, remainder) = pixels.as_chunks::<4>();
    assert!(remainder.is_empty());
    frames.iter().map(|p| p[0] - 16).collect()
}

// Measure the cue on each stream's playback clock independently of the sidecar.
fn cue_time(clip: &Path, frames: &[u8], audio: bool) -> f64 {
    let probe = run(Command::new("ffprobe").args(["-v", "error", "-show_streams", "-of", "json"]).arg(clip));
    let info: Value = serde_json::from_slice(&probe).unwrap();
    let streams = info["streams"].as_array().unwrap();
    assert_eq!(streams.len(), if audio { 2 } else { 1 });
    assert_eq!(streams[0]["codec_name"], "h264");
    assert_eq!(streams[0]["avg_frame_rate"], "30/1");
    let start = |i: usize| streams[i]["start_time"].as_str().unwrap().parse::<f64>().unwrap();
    let cue = start(0) + frames.iter().position(|&n| n == 75).unwrap() as f64 / 30.0;
    if audio {
        assert_eq!(streams[1]["codec_name"], "aac");
        let pcm =
            run(ffmpeg().arg("-i").arg(clip).args(["-vn", "-ar", "48000", "-ac", "1", "-f", "s16le", "-"]));
        let (samples, remainder) = pcm.as_chunks::<2>();
        assert!(remainder.is_empty());
        let tone = samples.iter().position(|&s| i16::from_le_bytes(s).unsigned_abs() > 200).unwrap();
        near(start(1) + tone as f64 / 48000.0, cue, 0.025);
    }
    cue
}

fn kill_log(desk: &Desk, kills: &[(f64, &str)]) -> PathBuf {
    let mut entries = String::new();
    for (i, (at, name)) in kills.iter().enumerate() {
        writeln!(
            entries,
            "01/15/2024 20:00:{at:07.4}  PARTY_KILL,{PLAYER},Player-2-{i:08X},\"{name}-Other\",0x548,0x80000000,0"
        ).unwrap();
    }
    log(desk, &entries)
}

#[test]
fn exact_trims_fractional_marks_and_fast_previews_all_copied_packets() {
    if !has_ffmpeg() {
        return;
    }
    for audio in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let desk = test_desk(tmp.path());
        let name = format!("{SESSION}.mp4");
        numbered_video(&desk.cfg.sessions.join(&name), audio);
        let (start, end) = desk.preview(&name, 0, 3.0, 5.0).unwrap();
        assert_eq!(desk.preview(&name, 0, 1.0, 6.0).unwrap(), (0.0, 6.0));
        assert!(!desk.cfg.inbox.exists());
        let (clip, _) = export(&desk, &name, 0, 3.0, 5.0, Mode::Fast);
        let frames = frame_numbers(&clip);
        assert_eq!(frames[0], 60);
        let last = *frames.last().unwrap();
        assert!(last > 150);
        near(start, if audio { 1.92 } else { 2.0 }, 0.000001);
        near(end, f64::from(last + 1) / 30.0, 0.000001);

        for (start, end, expected) in [(1.02, 2.0, 31..60), (1.00001, 2.001, 31..61), (2.116, 3.911, 64..118)]
        {
            let (clip, _) = export(&desk, &name, 0, start, end, Mode::Exact);
            assert_eq!(frame_numbers(&clip), expected.collect::<Vec<_>>(), "{start}..{end} audio={audio}");
        }
    }
}

#[test]
fn paired_import_keeps_frame_audio_and_events_aligned_through_retag() {
    if !has_ffmpeg() {
        return;
    }
    for audio in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let desk = test_desk(tmp.path());
        let video = tmp.path().join("raid.mp4");
        numbered_video(&video, audio);
        let name = desk.import_video(&video).unwrap();
        let log = kill_log(&desk, &[(0.5, "Before"), (2.5, "Foe"), (5.05, "After")]);
        let preview = desk.preview_log(&name, &log).unwrap();
        let anchor = preview.anchors.iter().find(|a| a.text.contains("Foe")).unwrap();
        desk.attach_log(&name, &fs::read(log).unwrap(), &preview.sha256, anchor.index, 2.5, "none").unwrap();

        for mode in [Mode::Exact, Mode::Fast] {
            let (clip, meta) = export(&desk, &name, 0, 1.0, 5.0, mode);
            let frames = frame_numbers(&clip);
            if mode == Mode::Exact {
                assert_eq!(frames, (30..150).collect::<Vec<_>>());
            } else {
                assert_eq!(frames[0], 0);
                assert!(*frames.last().unwrap() > 150);
            }
            let cue = cue_time(&clip, &frames, audio);
            let offset = meta["offset"].as_f64().unwrap();
            near(offset, cue - 1.5, 0.001);
            let events = meta["events"].as_array().unwrap();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0]["who"], "Foe");
            near(events[0]["t"].as_f64().unwrap(), cue, 0.001);

            // The gameplay companion describes the entire playable file, including Fast copy extras.
            let gameplay = read_json(&clip.with_extension("pepite.json"));
            near(gameplay["origin"]["start"].as_f64().unwrap(), 1.0 - offset, 0.000001);
            let duration = gameplay["media"]["duration"].as_f64().unwrap();
            let blows: Vec<_> = gameplay["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["type"] == "killing_blow")
                .map(|e| e["t"].as_f64().unwrap())
                .collect();
            assert_eq!(blows.len(), if mode == Mode::Fast { 3 } else { 1 });
            assert!(blows.iter().all(|t| (0.0..duration).contains(t)));
            assert!(blows.iter().any(|t| (t - cue).abs() < 0.001));
            assert_eq!(retag(&desk, &clip), meta);
        }
    }
}

#[test]
fn split_hls_uses_part_time_for_cuts_and_session_time_to_retag_across_a_new_split() {
    if !has_ffmpeg() {
        return;
    }
    for audio in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let desk = test_desk(tmp.path());
        let video = tmp.path().join("source.mp4");
        numbered_video(&video, audio);
        let dir = desk.cfg.sessions.join(SESSION);
        fs::create_dir(&dir).unwrap();
        run(ffmpeg()
            .arg("-i")
            .arg(&video)
            .args(["-c", "copy", "-f", "hls", "-hls_time", "2", "-hls_list_size", "0"])
            .args(["-hls_segment_type", "fmp4", "-hls_segment_filename"])
            .arg(dir.join("seg%05d.m4s"))
            .arg(dir.join("index.m3u8")));
        kill_log(&desk, &[(0.5, "Start"), (2.0, "Split"), (2.5, "Cue"), (2.9999, "Near"), (3.0, "End")]);
        let zero = parse_session_stamp(SESSION).unwrap();
        fs::write(dir.join("tags"), format!("{}\n{}\n{}\n", zero + 0.5, zero + 2.0, zero + 3.0)).unwrap();

        let (clip, meta) = export(&desk, SESSION, 0, 0.5, 3.0, Mode::Exact);
        let events: Vec<_> = meta["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e["who"].as_str().unwrap_or(e["kind"].as_str().unwrap()), e["t"].as_f64().unwrap()))
            .collect();
        assert_eq!(
            events,
            [("Start", 0.0), ("tag", 0.0), ("Split", 1.5), ("tag", 1.5), ("Cue", 2.0), ("Near", 2.4999)]
        );

        fs::write(dir.join("splits"), "1\n").unwrap();
        assert_eq!(desk.timeline(SESSION, 0).unwrap().moments.len(), 1);
        assert_eq!(retag(&desk, &clip), meta);

        for mode in [Mode::Exact, Mode::Fast] {
            let (clip, meta) = export(&desk, SESSION, 1, 0.5, 1.5, mode);
            assert_eq!(meta["session_time"], 2.5);
            let frames = frame_numbers(&clip);
            if mode == Mode::Exact {
                assert_eq!(frames, (75..105).collect::<Vec<_>>());
            } else {
                let (start, end) = desk.preview(SESSION, 1, 0.5, 1.5).unwrap();
                assert_eq!(frames[0], 60);
                assert_eq!(start, 0.0);
                near(end, f64::from(frames.last().unwrap() + 1) / 30.0 - 2.0, 0.000001);
            }
            let cue = cue_time(&clip, &frames, audio);
            assert_eq!(meta["events"][0]["who"], "Cue");
            near(meta["events"][0]["t"].as_f64().unwrap(), cue, 0.001);
            near(meta["offset"].as_f64().unwrap(), cue, 0.001);
            assert_eq!(retag(&desk, &clip), meta);
        }
    }
}

#[test]
fn hls_footage_joins_only_overlapping_segments_in_playlist_order() {
    let tmp = tempfile::tempdir().unwrap();
    let desk = test_desk(tmp.path());
    let dir = desk.store.root.join(SESSION);
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("init.mp4"), b"init").unwrap();
    let mut playlist = String::from("#EXTM3U\n");
    for i in [0, 2, 1, 3] {
        let file = format!("seg{i:05}.m4s");
        writeln!(playlist, "#EXTINF:6.0,\n{file}").unwrap();
        fs::write(dir.join(file), [i; 32768]).unwrap();
    }
    fs::write(dir.join("index.m3u8"), playlist).unwrap();
    let session = desk.session(SESSION).unwrap();
    let footage = session.footage(7.5, 18.0).unwrap();
    assert_eq!(footage.offset, 1.5);
    let path = footage.path().to_owned();
    assert_eq!(fs::read(&path).unwrap(), [b"init".as_slice(), &[2; 32768], &[1; 32768]].concat());
    drop(footage);
    assert!(!path.exists());

    fs::remove_file(dir.join("seg00001.m4s")).unwrap();
    assert!(session.footage(7.5, 18.0).is_err());
    assert!(
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().starts_with(".export-"))
    );
}
