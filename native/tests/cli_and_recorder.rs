use pepite_core::core::{
    config::Config,
    recorder::Recorder,
    store::{HlsSession, Store},
    time_util::{format_local_session_stamp, now_epoch},
};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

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
            .env("PATH", tmp.path()) // Do not run notify-send on the user's desktop.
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

const OPEN_PLAYLIST: &str = "#EXTM3U\n#EXTINF:6.0,\nseg00000.m4s\n";

fn recording(store: &Arc<Store>) -> HlsSession {
    let session = store.begin("wow").unwrap();
    fs::write(session.path.join("init.mp4"), b"init").unwrap();
    fs::write(session.path.join("seg00000.m4s"), vec![1u8; 2000]).unwrap();
    fs::write(session.path.join("index.m3u8"), OPEN_PLAYLIST).unwrap();
    session
}

fn recorder(store: &Arc<Store>, cap: u64) -> Recorder {
    let mut cfg = Config::from_map(&HashMap::new()).unwrap();
    cfg.sessions = store.root.clone();
    cfg.cap = cap;
    Recorder::new(cfg, Arc::clone(store), |_| false, None)
}

#[test]
fn recorder_start_finalizes_stale_session_and_prunes_over_cap() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().to_owned());
    let old = recording(&store);
    store.end();
    let kept = recording(&store);
    fs::write(kept.path.join("keep"), "").unwrap();

    // A crash left .live and the last playlist open.
    recorder(&store, 0).start().unwrap();
    assert!(!old.path.exists());
    assert!(store.live_name().is_empty());
    assert!(fs::read_to_string(kept.path.join("index.m3u8")).unwrap().ends_with("#EXT-X-ENDLIST\n"));
    assert!(store.finalize().is_empty());
}

#[test]
fn startup_leaves_unrelated_directories_and_legacy_playlists_untouched() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let store = Store::new(root.to_owned());
    let notes = root.join("2026-01-01_10-00-00");
    let personal = root.join(".keep-pepite-personal");
    let legacy = root.join("2026-01-02_10-00-00");
    for dir in [&notes, &personal, &legacy] {
        fs::create_dir(dir).unwrap();
    }
    fs::write(notes.join("notes.txt"), "important").unwrap();
    fs::write(personal.join("init.mp4"), "private").unwrap();
    fs::File::open(&personal).unwrap().set_modified(SystemTime::now() - Duration::from_secs(7200)).unwrap();
    fs::write(legacy.join("game"), "wow\n").unwrap();
    fs::write(legacy.join("index.m3u8"), OPEN_PLAYLIST).unwrap();
    fs::write(legacy.join("seg00000.m4s"), b"legacy").unwrap();

    recorder(&store, 120 << 30).start().unwrap();
    assert_eq!(fs::read(notes.join("notes.txt")).unwrap(), b"important");
    assert_eq!(fs::read(personal.join("init.mp4")).unwrap(), b"private");
    assert_eq!(fs::read_to_string(legacy.join("index.m3u8")).unwrap(), OPEN_PLAYLIST);
    assert!(store.prune(0).is_empty());
    let old = store.get("2026-01-02_10-00-00").unwrap();
    assert_eq!(old.parts()[0].duration, 6.0);
    fs::write(legacy.join("keep"), b"legacy keep").unwrap();
    assert!(old.unkeep().is_err());
    assert_eq!(fs::read(legacy.join("keep")).unwrap(), b"legacy keep");
    assert_eq!(fs::read(legacy.join("seg00000.m4s")).unwrap(), b"legacy");
}

#[test]
fn rotation_removes_the_oldest_recording_and_its_generated_files_first() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().to_owned());
    let oldest = recording(&store);
    store.end();
    fs::create_dir(oldest.path.join("thumbs")).unwrap();
    fs::write(oldest.path.join("thumbs/00000.jpg"), b"thumb").unwrap();
    fs::write(oldest.path.join(".part0.m3u8"), OPEN_PLAYLIST).unwrap();
    let newer = recording(&store);
    store.end();
    let cap = store.retention_sizes(&store.sessions())[&newer.name];
    assert_eq!(store.prune(cap), [oldest.name]);
    assert!(!oldest.path.exists());
    assert!(newer.path.is_dir());
    assert!(store.prune(cap).is_empty());
}

#[test]
fn rotation_counts_only_recordings_and_keeps_live_and_hardlinked_ranges() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().to_owned());
    let original = tmp.path().join("2025-01-01_10-00-00.mp4");
    fs::write(&original, vec![7; 10_000]).unwrap();
    let source = recording(&store);
    store.end();
    let kept = store.keep(&store.get(&source.name).unwrap(), 0.0, 3.0, None).unwrap();
    let live = recording(&store);
    let sizes = store.retention_sizes(&store.sessions());
    #[cfg(unix)]
    assert!(sizes[&source.name] < 2000, "The kept segment must only count once");
    let cap = sizes[&kept.name] + sizes[&live.name];
    assert!(store.prune(cap + sizes[&source.name]).is_empty());
    assert_eq!(store.prune(cap), [source.name]);
    assert!(!source.path.exists());
    assert_eq!(fs::read(kept.path.join("seg00000.m4s")).unwrap(), vec![1u8; 2000]);
    assert!(store.prune(0).is_empty());
    kept.unkeep().unwrap();
    assert_eq!(store.prune(0), [kept.name]);
    assert!(live.path.is_dir());
    assert_eq!(fs::read(original).unwrap(), vec![7; 10_000]);
}

#[test]
fn recording_never_reuses_an_existing_directory_or_deletes_added_files() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().to_owned());
    let now = now_epoch() as i64;
    let mut existing = Vec::new();
    for second in now..=now + 3 {
        let path = tmp.path().join(format_local_session_stamp(second));
        fs::create_dir(&path).unwrap();
        fs::write(path.join("game"), b"mine").unwrap();
        existing.push(path);
    }
    let new = recording(&store);
    assert!(!existing.contains(&new.path));
    store.end();
    fs::write(new.path.join("original.mp4"), b"private").unwrap();
    recorder(&store, 0).tidy();
    for path in existing {
        assert_eq!(fs::read(path.join("game")).unwrap(), b"mine");
    }
    assert_eq!(fs::read(new.path.join("original.mp4")).unwrap(), b"private");
}

#[cfg(unix)]
#[test]
fn cleanup_ignores_linked_directories_and_playlists() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("sessions");
    fs::create_dir(&root).unwrap();
    let store = Store::new(root.clone());
    let external = recording(&Store::new(tmp.path().to_owned()));
    let link = root.join("2025-01-01_10-00-00");
    symlink(&external.path, &link).unwrap();
    let session = recording(&store);
    store.end();
    let playlist = session.path.join("index.m3u8");
    fs::remove_file(&playlist).unwrap();
    symlink(external.path.join("index.m3u8"), &playlist).unwrap();
    let alias = recording(&store);
    store.end();
    let marker = alias.path.join(".pepite-session");
    fs::remove_file(&marker).unwrap();
    symlink(external.path.join(".pepite-session"), &marker).unwrap();

    recorder(&store, 0).start().unwrap();
    assert_eq!(fs::read_to_string(external.path.join("index.m3u8")).unwrap(), OPEN_PLAYLIST);
    assert!(link.is_symlink());
    assert!(playlist.is_symlink());
    assert_eq!(fs::read_to_string(alias.path.join("index.m3u8")).unwrap(), OPEN_PLAYLIST);
}

#[test]
fn startup_cleans_only_empty_abandoned_recordings() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().to_owned());
    let empty = store.begin("wow").unwrap();
    store.end();
    let partial = store.begin("wow").unwrap();
    fs::write(partial.path.join("seg00000.m4s"), b"recoverable").unwrap();
    store.end();
    let invalid = recording(&store);
    store.end();
    fs::write(invalid.path.join(".pepite-session"), b"other format").unwrap();
    recorder(&store, 0).start().unwrap();
    assert!(!empty.path.exists());
    assert_eq!(fs::read(partial.path.join("seg00000.m4s")).unwrap(), b"recoverable");
    assert_eq!(fs::read_to_string(invalid.path.join("index.m3u8")).unwrap(), OPEN_PLAYLIST);
}

#[test]
fn cleanup_reclaims_only_abandoned_keep_staging() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().to_owned());
    let session = recording(&store);
    store.end();
    let staging = tmp.path().join(".keep-pepite-test");
    fs::rename(session.path, &staging).unwrap();
    store.finalize();
    assert!(staging.exists());
    fs::File::open(&staging).unwrap().set_modified(SystemTime::now() - Duration::from_secs(7200)).unwrap();
    store.finalize();
    assert!(!staging.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn another_recorder_cannot_clear_the_live_session() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().to_owned());
    let mut first = recorder(&store, 0);
    first.start().unwrap();
    let live = recording(&store);
    let second = Store::new(tmp.path().to_owned());
    assert!(recorder(&second, 0).start().is_err());
    assert_eq!(store.live_name(), live.name);
    assert_eq!(fs::read_to_string(live.path.join("index.m3u8")).unwrap(), OPEN_PLAYLIST);
    drop(first);
    recorder(&second, 0).start().unwrap();
    assert!(!live.path.exists());
}

#[test]
fn foreign_live_file_is_never_overwritten() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().to_owned());
    let path = tmp.path().join(".live");
    fs::write(&path, "other program").unwrap();
    assert!(recorder(&store, 0).start().is_err());
    assert!(store.begin("wow").is_err());
    assert_eq!(fs::read(path).unwrap(), b"other program");
}
