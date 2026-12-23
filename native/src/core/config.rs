use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const WOW_PREFIX: &str = ".local/share/Steam/steamapps/compatdata/3603117959/pfx/drive_c/\
Program Files (x86)/World of Warcraft";

#[cfg(target_os = "macos")]
fn default_wow(_home: &Path) -> PathBuf {
    PathBuf::from("/Applications/World of Warcraft")
}

#[cfg(target_os = "windows")]
fn default_wow(_home: &Path) -> PathBuf {
    PathBuf::from(r"C:\Program Files (x86)\World of Warcraft")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn default_wow(home: &Path) -> PathBuf {
    home.join(WOW_PREFIX)
}

#[derive(Clone, Debug)]
pub struct Config {
    pub sessions: PathBuf,
    pub inbox: PathBuf,
    pub wow: PathBuf,
    pub port: u16,
    pub cap: u64,
    pub proc_name: Option<String>,
    pub host: String,
    pub monitor: String,
    pub audio: Option<String>,
    pub cs2: Option<PathBuf>,
    pub cs2_port: Option<u16>,
    pub cs2_proc: Option<String>,
    pub home: PathBuf,
    pub t3_project: String,
}

fn default_inbox(home: &Path) -> PathBuf {
    let existing = home.join("Documents/projects/wow-videos/inbox");
    if existing.is_dir() { existing } else { home.join("Videos/pepite") }
}

fn default_home(env: &HashMap<String, String>) -> PathBuf {
    if let Some(h) = env.get("HOME").filter(|s| !s.is_empty()) {
        return PathBuf::from(h);
    }
    if let Some(h) = env.get("USERPROFILE").filter(|s| !s.is_empty()) {
        return PathBuf::from(h);
    }
    PathBuf::from(".")
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let env: HashMap<String, String> = std::env::vars().collect();
        Self::from_map(&env)
    }

    pub fn from_map(env: &HashMap<String, String>) -> Result<Self> {
        let get = |name: &str| env.get(&format!("PEPITE_{name}")).cloned();
        let home = default_home(env);
        let sessions = match get("DIR") {
            Some(dir) => PathBuf::from(dir),
            None => {
                let legacy = Path::new("/mnt/storage/wow-sessions");
                if legacy.is_dir() { legacy.to_path_buf() } else { home.join("Videos/wow-sessions") }
            }
        };
        let inbox = get("INBOX").map(PathBuf::from).unwrap_or_else(|| default_inbox(&home));
        let wow = get("WOW").map(PathBuf::from).unwrap_or_else(|| default_wow(&home));
        let port = get("PORT")
            .unwrap_or_else(|| "8765".into())
            .parse::<u16>()
            .context("PEPITE_PORT must be a valid port")?;
        let cap_gb = get("CAP_GB")
            .unwrap_or_else(|| "120".into())
            .parse::<f64>()
            .context("PEPITE_CAP_GB must be a number")?;
        anyhow::ensure!(cap_gb.is_finite() && cap_gb >= 0.0, "PEPITE_CAP_GB must be a nonnegative number");
        let cap = (cap_gb * (1024_f64.powi(3))) as u64;
        let cs2_port =
            get("CS2_PORT").filter(|s| !s.is_empty()).unwrap_or_else(|| "8766".into()).parse::<u16>().ok();
        Ok(Self {
            sessions,
            inbox,
            wow,
            port,
            cap,
            proc_name: get("PROC"),
            host: get("HOST").unwrap_or_default(),
            monitor: env.get("GSR_MONITOR").cloned().unwrap_or_default(),
            audio: get("AUDIO"),
            cs2: get("CS2").filter(|s| !s.is_empty()).map(PathBuf::from),
            cs2_port,
            cs2_proc: get("CS2_PROC"),
            home,
            t3_project: get("T3_PROJECT").unwrap_or_default().trim().to_owned(),
        })
    }
}
