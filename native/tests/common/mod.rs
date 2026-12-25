use pepite_core::core::{Desk, config::Config};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;

pub fn has_ffmpeg() -> bool {
    Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success())
        && Command::new("ffprobe").arg("-version").output().is_ok_and(|o| o.status.success())
}

pub fn test_desk(tmp: &Path) -> std::sync::Arc<Desk> {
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

pub fn make_test_hls(dir: &Path, seconds: u32) {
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
