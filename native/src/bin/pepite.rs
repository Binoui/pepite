use pepite_core::core::{
    Desk, clip_format,
    config::Config,
    games::cs2::collect,
    recorder,
    sample::{find_in_path, run_sample},
};
use std::env;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

const USAGE: &str = "\
usage: pepite <command>
  autostart         start the background recorder (only on $PEPITE_HOST, if set)
  open              open Pépite without starting capture (Alt+F10)
  desktop           open Pépite without starting capture
  desktop --sample  try a synthetic WoW double kill in a private desktop window
  tag               tag this moment of the live session (Alt+F12)
  split             start a new part of the live session (Alt+F11)
  retag             add the game's moments to clips exported without them
  retag --gameplay  create or refresh local WoW clip companions from logs and addon saves
  read <file>       validate and print a .pepite.json gameplay companion
  setup cs2         install Counter-Strike 2's Game State Integration config
  watch             run the Linux background recorder (autostart runs it via systemd)";

fn find_desktop_binary() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("PEPITE_DESKTOP") {
        let p = PathBuf::from(explicit);
        return p.is_file().then_some(p);
    }
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(if cfg!(windows) { "pepite-desktop.exe" } else { "pepite-desktop" });
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    find_in_path("pepite-desktop")
}

fn notify(text: &str, icon: &str, ms: u32) {
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("notify-send")
            .args(["-a", "Pépite", "-t", &ms.to_string(), "-i", icon, text])
            .spawn();
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (text, icon, ms);
    }
}

fn launch_desktop(binary: &PathBuf) -> Result<i32, String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = Command::new(binary).exec();
        Err(format!("Cannot launch pepite-desktop ({err})."))
    }
    #[cfg(not(unix))]
    {
        let status =
            Command::new(binary).status().map_err(|e| format!("Cannot launch pepite-desktop ({e})."))?;
        Ok(status.code().unwrap_or(1))
    }
}

#[cfg(target_os = "linux")]
fn autostart(cfg: &Config) -> Result<(), String> {
    if !cfg.host.is_empty() {
        let host = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
        if host.trim() != cfg.host {
            return Ok(());
        }
    }
    let active = Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", "pepite-recorder"])
        .status()
        .is_ok_and(|s| s.success());
    if active {
        return Ok(());
    }
    let exe = env::current_exe().map_err(|e| format!("Cannot locate pepite binary: {e}"))?;
    let mut cmd = Command::new("systemd-run");
    cmd.args(["--user", "--unit=pepite-recorder", "--collect", "-q"]);
    let keep = ["WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "HYPRLAND_INSTANCE_SIGNATURE", "PATH"];
    for key in keep {
        if env::var_os(key).is_some() {
            cmd.args(["-E", key]);
        }
    }
    for (key, _) in env::vars() {
        if key.starts_with("PEPITE_") || key.starts_with("GSR_") {
            cmd.args(["-E", &key]);
        }
    }
    cmd.arg(exe).arg("watch");
    let status = cmd.status().map_err(|e| format!("Cannot start pepite-recorder via systemd-run: {e}"))?;
    if !status.success() {
        return Err("systemd-run could not start pepite-recorder.".into());
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn autostart(_cfg: &Config) -> Result<(), String> {
    Err("Background recording autostart is only supported on Linux (systemd).".into())
}

fn run() -> Result<i32, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if matches!(refs.as_slice(), ["-h" | "--help" | "help"]) {
        println!("{USAGE}");
        return Ok(0);
    }
    if matches!(refs.as_slice(), ["-V" | "--version"]) {
        println!("pepite {}", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }

    let cfg = Config::from_env()
        .map_err(|_| "Check that PEPITE_PORT is an integer and PEPITE_CAP_GB is a number.".to_owned())?;

    match refs.as_slice() {
        ["autostart"] => {
            autostart(&cfg)?;
            Ok(0)
        }
        ["open"] | ["desktop"] => {
            let binary = find_desktop_binary().ok_or_else(|| {
                "Install pepite-desktop first. See the build instructions in the README.".to_owned()
            })?;
            launch_desktop(&binary)
        }
        ["desktop", "--sample"] => {
            let binary = find_desktop_binary().ok_or_else(|| {
                "Install pepite-desktop first. See the build instructions in the README.".to_owned()
            })?;
            run_sample(&cfg, &binary).map_err(|e| format!("Cannot open the sample. {e}"))
        }
        ["tag"] => {
            let desk = Desk::new(cfg);
            match desk.tag() {
                Ok((_, _, _, count)) => {
                    let msg = format!("Tagged ({count} this session)");
                    notify(&msg, "bookmark-new", 1500);
                    println!("{msg}");
                    Ok(0)
                }
                Err(e) => {
                    let msg = e.to_string();
                    notify(&msg, "bookmark-new", 1500);
                    Err(msg)
                }
            }
        }
        ["split"] => {
            let desk = Desk::new(cfg);
            match desk.split() {
                Ok((_, part)) => {
                    let msg = format!("Part {} started", part + 1);
                    notify(&msg, "media-record", 2500);
                    println!("{msg}");
                    Ok(0)
                }
                Err(e) => {
                    let msg = e.to_string();
                    notify(&msg, "media-record", 2500);
                    Err(msg)
                }
            }
        }
        ["retag"] => {
            Desk::new(cfg).retag(false);
            Ok(0)
        }
        ["retag", "--gameplay"] => {
            Desk::new(cfg).retag(true);
            Ok(0)
        }
        ["read", path] => {
            let raw = std::fs::read(path).map_err(|e| format!("Cannot read {path}: {e}"))?;
            let val: serde_json::Value =
                serde_json::from_slice(&raw).map_err(|e| format!("Invalid JSON in {path}: {e}"))?;
            let obj = val.as_object().ok_or_else(|| "Expected a JSON object.".to_owned())?;
            let lines = clip_format::read(obj).map_err(|e| e.to_string())?;
            for line in lines {
                println!("{line}");
            }
            Ok(0)
        }
        ["setup", "cs2"] => {
            let path = collect::setup(&cfg).map_err(|e| e.to_string())?;
            println!("{}", path.display());
            Ok(0)
        }
        ["watch"] => {
            recorder::watch(&cfg).map_err(|e| e.to_string())?;
            Ok(0)
        }
        _ => Err(USAGE.to_owned()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code as u8),
        Err(msg) => {
            eprintln!("{msg}");
            ExitCode::from(1)
        }
    }
}
