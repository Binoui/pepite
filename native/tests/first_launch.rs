use pepite_core::core::config::Config;
use std::collections::HashMap;
use std::fs;
use std::process::Command;

fn cli() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pepite"));
    cmd.env_clear();
    cmd
}

#[test]
fn defaults_prefer_existing_imports_and_respect_explicit_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let mut env = HashMap::from([("HOME".to_string(), home.display().to_string())]);
    assert_eq!(Config::from_map(&env).unwrap().inbox, home.join("Videos/pepite"));
    let old = home.join("Documents/projects/wow-videos/inbox");
    fs::create_dir_all(&old).unwrap();
    assert_eq!(Config::from_map(&env).unwrap().inbox, old);

    for (name, value) in [
        ("PEPITE_DIR", "sessions"),
        ("PEPITE_INBOX", "my clips"),
        ("PEPITE_WOW", "games/WoW"),
        ("PEPITE_PORT", "obsolete"),
        ("PEPITE_HOST", "gaming"),
        ("PEPITE_CAP_GB", "12.5"),
        ("GSR_MONITOR", "DP-2"),
        ("PEPITE_AUDIO", "WoW"),
        ("PEPITE_PROC", "WowClassic.exe"),
        ("PEPITE_CS2_PORT", "9123"),
        ("PEPITE_T3_PROJECT", "edits"),
    ] {
        env.insert(name.into(), value.into());
    }
    let cfg = Config::from_map(&env).unwrap();
    assert_eq!(cfg.sessions, std::path::Path::new("sessions"));
    assert_eq!(cfg.inbox, std::path::Path::new("my clips"));
    assert_eq!(cfg.wow, std::path::Path::new("games/WoW"));
    assert_eq!(cfg.cap, 25 << 29);
    assert_eq!(cfg.host, "gaming");
    assert_eq!(cfg.monitor, "DP-2");
    assert_eq!(cfg.audio.as_deref(), Some("WoW"));
    assert_eq!(cfg.proc_name.as_deref(), Some("WowClassic.exe"));
    assert_eq!(cfg.cs2_port, Some(9123));
    assert_eq!(cfg.t3_project, "edits");
}

#[test]
fn invalid_cap_identifies_the_setting_that_needs_repair() {
    for cap in ["invalid", "-1", "inf"] {
        let out = cli().arg("open").env("PEPITE_CAP_GB", cap).output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success());
        assert!(err.contains("PEPITE_CAP_GB") && !err.contains("PORT"), "{err}");
    }
}

#[cfg(unix)]
fn stub(path: &std::path::Path, command: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, format!("#!/bin/sh\n{command}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
#[test]
fn editor_shortcuts_leave_capture_alone_and_autostart_still_forwards_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let sessions = home.join("Raid recordings");
    let inbox = home.join("My clips");
    let wow = home.join("World of Warcraft");
    let desktop = home.join("pepite-desktop");
    let log = home.join("calls");
    stub(
        &desktop,
        r#"printf 'editor\n%s\n%s\n%s\n' "$PEPITE_DIR" "$PEPITE_INBOX" "$PEPITE_WOW" >> "$HOME/calls""#,
    );
    stub(&home.join("systemctl"), r#"echo "$*" >> "$HOME/calls"; exit 3"#);
    stub(&home.join("systemd-run"), r#"echo "$*" >> "$HOME/calls""#);
    stub(&home.join("gpu-screen-recorder"), r#"echo capture >> "$HOME/calls""#);
    let run = |arg| {
        let out = cli()
            .arg(arg)
            .env("HOME", home)
            .env("PATH", home)
            .env("PEPITE_DESKTOP", &desktop)
            .env("PEPITE_DIR", &sessions)
            .env("PEPITE_INBOX", &inbox)
            .env("PEPITE_WOW", &wow)
            .env("GSR_MONITOR", "DP-1")
            .env("PEPITE_PORT", "obsolete")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    for arg in ["open", "desktop"] {
        run(arg);
        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            format!("editor\n{}\n{}\n{}\n", sessions.display(), inbox.display(), wow.display())
        );
        fs::remove_file(&log).unwrap();
    }
    assert!(!sessions.exists());
    #[cfg(target_os = "linux")]
    {
        run("autostart");
        let calls = fs::read_to_string(log).unwrap();
        assert!(calls.starts_with("--user is-active --quiet pepite-recorder\n"));
        assert!(calls.contains("--unit=pepite-recorder"));
        for key in ["PEPITE_DIR", "PEPITE_INBOX", "PEPITE_WOW", "GSR_MONITOR"] {
            assert!(calls.contains(&format!("-E {key} ")), "{calls}");
        }
        assert!(calls.ends_with(" watch\n"));
    }
}

#[test]
fn checking_folders_leaves_fresh_and_existing_directories_alone() {
    use pepite_core::core::startup::check_folder;
    let tmp = tempfile::tempdir().unwrap();
    let sessions = tmp.path().join("Videos/wow-sessions");
    check_folder(&sessions, "PEPITE_DIR").unwrap();
    assert!(!tmp.path().join("Videos").exists());
    fs::create_dir_all(&sessions).unwrap();
    let file = sessions.join("Raid.mp4");
    fs::write(&file, b"preserve").unwrap();
    check_folder(&sessions, "PEPITE_DIR").unwrap();
    for (path, key) in [(&file, "PEPITE_DIR"), (&file.join("sample"), "PEPITE_INBOX")] {
        let msg = check_folder(path, key).unwrap_err().to_string();
        assert!(msg.contains(&path.display().to_string()) && msg.contains(key), "{msg}");
    }
    assert_eq!(fs::read_dir(sessions).unwrap().count(), 1);
    assert_eq!(fs::read(file).unwrap(), b"preserve");
}

#[cfg(unix)]
#[test]
fn dangling_or_read_only_recording_paths_do_not_pass_the_write_check() {
    use pepite_core::core::startup::check_folder;
    use std::os::unix::fs::{PermissionsExt, symlink};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("unmounted");
    let link = tmp.path().join("recordings");
    symlink(&dir, &link).unwrap();
    assert!(check_folder(&link, "PEPITE_DIR").is_err());
    fs::create_dir(&dir).unwrap();
    check_folder(&link, "PEPITE_DIR").unwrap();
    if unsafe { libc::geteuid() } != 0 {
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let err = check_folder(&link, "PEPITE_DIR").unwrap_err().to_string();
        assert!(err.contains("PEPITE_DIR") && err.contains("permissions"), "{err}");
    }
}

#[cfg(unix)]
#[test]
fn sample_names_missing_tools_and_unwritable_destinations_before_launch() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let scratch = home.join("tmp");
    fs::create_dir(&scratch).unwrap();
    let file = home.join("blocked");
    fs::write(&file, "preserve").unwrap();
    let desktop = home.join("pepite-desktop");
    stub(&desktop, "exit 42");
    for expected in ["ffmpeg", "ffprobe", "PEPITE_INBOX"] {
        let out = cli()
            .args(["desktop", "--sample"])
            .env("HOME", home)
            .env("TMPDIR", &scratch)
            .env("PATH", home)
            .env("PEPITE_DESKTOP", &desktop)
            .env("PEPITE_DIR", home.join("sessions"))
            .env("PEPITE_INBOX", &file)
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1));
        assert!(err.contains(expected), "{err}");
        assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0);
        if expected != "PEPITE_INBOX" {
            stub(&home.join(expected), "exit 42");
        }
    }
    assert_eq!(fs::read_to_string(file).unwrap(), "preserve");
}
