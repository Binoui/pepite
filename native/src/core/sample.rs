use super::{config::Config, ffmpeg, time_util::local_ymdhms_to_epoch};
use anyhow::{Context, Result, bail};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const DURATION: u32 = 18;
const KILLS: &[(u32, &str, u32)] = &[(8, "Ember", 440), (10, "Frost", 660)];

pub fn find_in_path(program: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(program);
        if is_executable(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let with_exe = dir.join(format!("{program}.exe"));
            if is_executable(&with_exe) {
                return Some(with_exe);
            }
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else { return false };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn sample_config(cfg: &Config, root: &Path) -> Result<Config> {
    for tool in ["ffmpeg", "ffprobe"] {
        if find_in_path(tool).is_none() {
            bail!("Install {tool} to open the desktop sample.");
        }
    }

    let mut sample = cfg.clone();
    sample.sessions = root.join("sessions");
    sample.wow = root.join("wow");
    sample.inbox = cfg.inbox.join("sample");
    sample.port = 0;
    sample.t3_project = String::new();

    fs::create_dir_all(&sample.sessions)?;
    let video = sample.sessions.join("2025-06-14_20-00-00.mp4");
    let hue = KILLS.iter().map(|(at, _, _)| format!("90*gte(t,{at})")).collect::<Vec<_>>().join("+");
    let tones = KILLS
        .iter()
        .map(|(at, _, hz)| format!("0.14*sin(2*PI*{hz}*t)*exp(-4*abs(t-{at}))"))
        .collect::<Vec<_>>()
        .join("+");

    let output = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            &format!("mandelbrot=s=480x270:r=24:maxiter=64:end_scale=0.01,hue=h='{hue}'"),
            "-f",
            "lavfi",
            "-i",
            &format!("aevalsrc={tones}"),
            "-t",
            &DURATION.to_string(),
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-g",
            "24",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
        ])
        .arg(&video)
        .output()
        .context("ffmpeg could not create the sample.")?;

    if !output.status.success() || !video.is_file() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr.trim();
        let msg = if reason.is_empty() { "Check libx264 and AAC support." } else { reason };
        bail!("ffmpeg could not create the sample. {msg}");
    }
    if ffmpeg::duration(&video).is_none_or(|d| d <= 0.0) {
        bail!("ffprobe could not read the sample recording.");
    }

    let logs = sample.wow.join("Logs");
    fs::create_dir_all(&logs)?;
    let _ = local_ymdhms_to_epoch(2025, 6, 14, 20, 0, 0);
    let log = logs.join("WoWCombatLog-061425_200000.txt");
    let mut lines = String::new();
    lines.push_str("06/14/2025 20:00:00.0000  ZONE_CHANGE,489,\"Warsong Gulch\",0\n");
    for &(at, name, _) in KILLS {
        lines.push_str(&format!(
            "06/14/2025 20:00:{at:02}.0000  PARTY_KILL,Player-1-00000001,\"Nova\",0x511,0x0,\
             Player-2-{at:08X},\"{name}\",0x548,0x0,0\n"
        ));
    }
    lines.push_str(&format!("06/14/2025 20:00:{DURATION:02}.0000  ZONE_CHANGE,0,\"UNKNOWN AREA\",0\n"));
    fs::write(&log, lines)?;
    Ok(sample)
}

pub fn run_sample(cfg: &Config, binary: &Path) -> Result<i32> {
    let dir = tempfile::Builder::new().prefix("pepite-sample-").tempdir()?;
    let sample = sample_config(cfg, dir.path())?;
    let status = Command::new(binary)
        .env("PEPITE_DIR", &sample.sessions)
        .env("PEPITE_INBOX", &sample.inbox)
        .env("PEPITE_WOW", &sample.wow)
        .env("PEPITE_T3_PROJECT", "")
        .status()
        .with_context(|| format!("Cannot launch {}", binary.display()))?;
    Ok(status.code().unwrap_or(1))
}
