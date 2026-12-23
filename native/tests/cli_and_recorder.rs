use pepite_core::core::{
    config::Config,
    recorder::{GameSpec, Recorder},
    store::Store,
};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

fn pepite_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pepite"))
}

fn has_ffmpeg() -> bool {
    Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success())
        && Command::new("ffprobe").arg("-version").output().is_ok_and(|o| o.status.success())
}

#[test]
fn cli_tag_split_and_version_work_directly_on_disk() {
    let tmp = tempfile::tempdir().unwrap();
    let sessions = tmp.path().join("sessions");
    let inbox = tmp.path().join("inbox");
    fs::create_dir_all(&sessions).unwrap();

    // --version & --help
    let ver = Command::new(pepite_bin()).arg("--version").output().unwrap();
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).starts_with("pepite "));

    // `pepite read` on official clip-format fixture
    let duel =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("docs/clip-format/duel.pepite.json");
    let read_out = Command::new(pepite_bin()).arg("read").arg(&duel).output().unwrap();
    assert!(read_out.status.success(), "read failed: {}", String::from_utf8_lossy(&read_out.stderr));
    let read_text = String::from_utf8_lossy(&read_out.stdout);
    assert!(read_text.contains("Ember") && read_text.contains("Durotar"));

    // Seed a live HLS session
    let store = Store::new(sessions.clone());
    let live = store.begin("wow").unwrap();
    fs::write(live.path.join("init.mp4"), b"init").unwrap();
    fs::write(live.path.join("seg00000.m4s"), b"seg0").unwrap();
    fs::write(live.path.join("index.m3u8"), "#EXTM3U\n#EXTINF:6.0,\nseg00000.m4s\n").unwrap();

    let run = |args: &[&str]| {
        Command::new(pepite_bin())
            .args(args)
            .env("PEPITE_DIR", &sessions)
            .env("PEPITE_INBOX", &inbox)
            .env("PEPITE_WOW", tmp.path().join("wow"))
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap()
    };

    let tag = run(&["tag"]);
    assert!(tag.status.success(), "tag failed: {}", String::from_utf8_lossy(&tag.stderr));
    assert!(String::from_utf8_lossy(&tag.stdout).contains("Tagged (1 this session)"));
    assert_eq!(live.tags().len(), 1);

    let split = run(&["split"]);
    assert!(split.status.success(), "split failed: {}", String::from_utf8_lossy(&split.stderr));
    assert!(String::from_utf8_lossy(&split.stdout).contains("Part 2 started"));
    assert_eq!(live.splits(), vec![1]);
}

#[test]
fn cli_desktop_sample_prepares_isolated_sample_and_cleans_up() {
    if !has_ffmpeg() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let sessions = tmp.path().join("sessions");
    let inbox = tmp.path().join("inbox");
    let wow = tmp.path().join("wow");
    let scratch = tmp.path().join("scratch");
    let record = tmp.path().join("desktop-env.txt");
    fs::create_dir_all(&sessions).unwrap();
    fs::create_dir_all(&wow).unwrap();
    fs::create_dir_all(&scratch).unwrap();

    let fake_desktop = tmp.path().join("fake-desktop.sh");
    fs::write(
        &fake_desktop,
        format!(
            "#!/bin/sh\n\
             printf '%s\\n%s\\n%s\\n%s\\n' \"$PEPITE_DIR\" \"$PEPITE_INBOX\" \"$PEPITE_WOW\" \"$PEPITE_T3_PROJECT\" > '{}'\n\
             test -f \"$PEPITE_DIR/2025-06-14_20-00-00.mp4\" || exit 2\n\
             test -f \"$PEPITE_WOW/Logs/WoWCombatLog-061425_200000.txt\" || exit 3\n\
             exit 17\n",
            record.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fake_desktop, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let out = Command::new(pepite_bin())
        .args(["desktop", "--sample"])
        .env("PEPITE_DIR", &sessions)
        .env("PEPITE_INBOX", &inbox)
        .env("PEPITE_WOW", &wow)
        .env("PEPITE_T3_PROJECT", "real-project")
        .env("PEPITE_DESKTOP", &fake_desktop)
        .env("TMPDIR", &scratch)
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(17), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    // Temp dir cleaned up after exit
    assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0);
    // Original dirs untouched
    assert_eq!(fs::read_dir(&sessions).unwrap().count(), 0);
    let recorded = fs::read_to_string(&record).unwrap();
    let lines: Vec<&str> = recorded.lines().collect();
    assert_eq!(lines[1], inbox.join("sample").to_string_lossy());
    assert_eq!(lines[3], "");
}

#[test]
fn recorder_start_finalizes_stale_session_and_prunes_over_cap() {
    let tmp = tempfile::tempdir().unwrap();
    let sessions = tmp.path().join("sessions");
    fs::create_dir_all(&sessions).unwrap();

    // Stale unclosed session + old large session
    let old = sessions.join("2026-01-01_10-00-00");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("init.mp4"), vec![0u8; 2000]).unwrap();
    fs::write(old.join("seg00000.m4s"), vec![1u8; 2000]).unwrap();
    fs::write(old.join("index.m3u8"), "#EXTM3U\n#EXTINF:6.0,\nseg00000.m4s\n").unwrap();

    let kept = sessions.join("2026-01-02_10-00-00");
    fs::create_dir_all(&kept).unwrap();
    fs::write(kept.join("init.mp4"), vec![0u8; 2000]).unwrap();
    fs::write(kept.join("seg00000.m4s"), vec![2u8; 2000]).unwrap();
    fs::write(kept.join("index.m3u8"), "#EXTM3U\n#EXTINF:6.0,\nseg00000.m4s\n").unwrap();
    fs::write(kept.join("keep"), "").unwrap();

    let mut env = HashMap::new();
    env.insert("PEPITE_DIR".into(), sessions.to_string_lossy().into_owned());
    env.insert("PEPITE_CAP_GB".into(), "0".into());
    let cfg = Config::from_map(&env).unwrap();
    let store = Store::new(sessions.clone());
    let flag = Arc::new(AtomicBool::new(false));
    let flag_ref = Arc::clone(&flag);
    let games = vec![GameSpec {
        id: "wow",
        title: "World of Warcraft",
        procs: vec!["FakeWow".into()],
        audio: "World of Warcraft".into(),
        has_cs2_collector: false,
    }];

    let rec = Recorder::new(cfg, store, move |_| flag_ref.load(Ordering::Relaxed), Some(games));
    rec.start().unwrap();

    // Unkept old session rotated out (cap = 0), kept session closed with ENDLIST and preserved!
    assert!(!old.exists());
    assert!(kept.exists());
    assert!(fs::read_to_string(kept.join("index.m3u8")).unwrap().contains("#EXT-X-ENDLIST"));
}
