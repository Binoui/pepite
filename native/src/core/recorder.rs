use super::{
    config::Config,
    games::cs2::collect::{self as cs2_collect, Listener as Cs2Listener},
    store::{HlsSession, Store},
    time_util::format_now_local_iso_secs,
};
use anyhow::Result;
use serde_json::Value;
use std::fs;
use std::process::{Child, Command};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

pub const TICK: Duration = Duration::from_secs(3);
pub const PRUNE_EVERY: usize = 20;
pub const STOP_WAIT: Duration = Duration::from_secs(15);

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

fn log_line(text: &str) {
    let ts = format_now_local_iso_secs();
    let clock = ts.get(11..19).unwrap_or(&ts);
    println!("{clock} {text}");
}

#[derive(Clone, Debug)]
pub struct GameSpec {
    pub id: &'static str,
    pub title: &'static str,
    pub procs: Vec<String>,
    pub audio: String,
    pub has_cs2_collector: bool,
}

pub fn default_games(cfg: &Config) -> Vec<GameSpec> {
    vec![
        GameSpec {
            id: "wow",
            title: "World of Warcraft",
            procs: vec![cfg.proc_name.clone().unwrap_or_else(|| "Wow.exe".into())],
            audio: cfg.audio.clone().unwrap_or_else(|| "World of Warcraft".into()),
            has_cs2_collector: false,
        },
        GameSpec {
            id: "cs2",
            title: "Counter-Strike 2",
            procs: vec![cfg.cs2_proc.clone().unwrap_or_else(|| "cs2".into())],
            audio: "Counter-Strike 2".into(),
            has_cs2_collector: true,
        },
    ]
}

#[cfg(target_os = "linux")]
pub fn game_running(proc_name: &str) -> bool {
    let Ok(entries) = fs::read_dir("/proc") else { return false };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(s) = name.to_str() else { continue };
        if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(comm) = fs::read_to_string(entry.path().join("comm"))
                && comm.trim() == proc_name
            {
                return true;
            }
        }
    }
    false
}

#[cfg(not(target_os = "linux"))]
pub fn game_running(_proc_name: &str) -> bool {
    false
}

pub fn monitor(cfg: &Config) -> String {
    if !cfg.monitor.is_empty() {
        return cfg.monitor.clone();
    }
    let Ok(out) = Command::new("hyprctl").args(["monitors", "-j"]).output() else {
        return "DP-3".into();
    };
    let Ok(Value::Array(monitors)) = serde_json::from_slice::<Value>(&out.stdout) else {
        return "DP-3".into();
    };
    if monitors.iter().any(|m| m.get("name").and_then(Value::as_str) == Some("DP-3")) {
        return "DP-3".into();
    }
    monitors
        .iter()
        .find(|m| m.get("focused").and_then(Value::as_bool) == Some(true))
        .and_then(|m| m.get("name").and_then(Value::as_str))
        .unwrap_or("DP-3")
        .to_owned()
}

pub fn gsr_command(cfg: &Config, session: &HlsSession, audio: &str) -> Vec<String> {
    let seg_pattern = session.path.join("seg%05d.m4s");
    let ffmpeg_opts = format!(
        "hls_time=6;hls_list_size=0;hls_playlist_type=event;hls_segment_type=fmp4;\
         hls_fmp4_init_filename=init.mp4;hls_segment_filename={}",
        seg_pattern.display()
    );
    vec![
        "gpu-screen-recorder".into(),
        "-w".into(),
        monitor(cfg),
        "-f".into(),
        "60".into(),
        "-k".into(),
        "h264".into(),
        "-q".into(),
        "very_high".into(),
        "-bm".into(),
        "qp".into(),
        "-keyint".into(),
        "1".into(),
        "-c".into(),
        "hls".into(),
        "-a".into(),
        format!("app:{audio}"),
        "-ac".into(),
        "aac".into(),
        "-ffmpeg-opts".into(),
        ffmpeg_opts,
        "-o".into(),
        session.path.join("index.m3u8").to_string_lossy().into_owned(),
    ]
}

pub struct Recorder<F = fn(&str) -> bool>
where
    F: Fn(&str) -> bool,
{
    pub cfg: Config,
    pub store: Arc<Store>,
    running: F,
    pub games: Vec<GameSpec>,
    pub active_game: Option<GameSpec>,
    #[cfg(target_os = "linux")]
    directory_lock: Option<DirectoryLock>,
    gsr: Option<Child>,
    collector: Option<Cs2Listener>,
    pub ticks: usize,
}

#[cfg(target_os = "linux")]
struct DirectoryLock(fs::File);

#[cfg(target_os = "linux")]
impl Drop for DirectoryLock {
    fn drop(&mut self) {
        // A concurrent fork can briefly hold another descriptor until exec.
        let _ = self.0.unlock();
    }
}

impl<F: Fn(&str) -> bool> Recorder<F> {
    pub fn new(cfg: Config, store: Arc<Store>, running: F, games: Option<Vec<GameSpec>>) -> Self {
        let games = games.unwrap_or_else(|| default_games(&cfg));
        Self {
            cfg,
            store,
            running,
            games,
            active_game: None,
            #[cfg(target_os = "linux")]
            directory_lock: None,
            gsr: None,
            collector: None,
            ticks: 0,
        }
    }

    pub fn start(&mut self) -> Result<()> {
        fs::create_dir_all(&self.store.root)?;
        // Only a sole watcher can treat a leftover .live as a crashed capture.
        #[cfg(target_os = "linux")]
        let lock = {
            let dir = fs::File::open(&self.store.root)?;
            dir.try_lock().map_err(|e| {
                anyhow::anyhow!(
                    "Cannot lock {}. Check for another Pépite recorder. {e}",
                    self.store.root.display()
                )
            })?;
            DirectoryLock(dir)
        };
        self.store.end();
        self.store.ensure_idle()?;
        #[cfg(target_os = "linux")]
        {
            self.directory_lock = Some(lock);
        }
        self.tidy();
        Ok(())
    }

    pub fn tidy(&self) {
        for name in self.store.finalize() {
            log_line(&format!("closed {name}"));
        }
        for name in self.store.prune(self.cfg.cap) {
            log_line(&format!("rotate out {name}"));
        }
    }

    pub fn tick(&mut self) {
        if let Some(ref game) = self.active_game
            && let Some(ref mut child) = self.gsr
            && child.try_wait().ok().flatten().is_some()
        {
            log_line(&format!("{} recorder exited on its own", game.title));
            self.stop();
            self.tidy();
        }

        if let Some(ref game) = self.active_game {
            if !game.procs.iter().any(|p| (self.running)(p)) {
                log_line(&format!("{} closed, stopping", game.title));
                self.stop();
                self.tidy();
            }
        } else {
            let matched = self.games.iter().find(|g| g.procs.iter().any(|p| (self.running)(p))).cloned();
            if let Some(game) = matched
                && let Ok(session) = self.store.begin(game.id)
            {
                log_line(&format!("{} running, recording {}", game.title, session.name));
                let args = gsr_command(&self.cfg, &session, &game.audio);
                match Command::new(&args[0]).args(&args[1..]).spawn() {
                    Ok(child) => {
                        self.gsr = Some(child);
                        if game.has_cs2_collector {
                            let s_clone = session.clone();
                            match cs2_collect::collect(&self.cfg, move |events| s_clone.add_events(events)) {
                                Ok(listener) => self.collector = Some(listener),
                                Err(e) => log_line(&format!("{} events off: {e}", game.title)),
                            }
                        }
                        self.active_game = Some(game);
                    }
                    Err(e) => {
                        log_line(&format!("could not start recorder for {}: {e}", game.title));
                        self.store.end();
                    }
                }
            }
        }

        self.ticks += 1;
        if self.ticks.is_multiple_of(PRUNE_EVERY) {
            self.tidy();
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.gsr.take() {
            #[cfg(unix)]
            unsafe {
                libc::kill(child.id() as libc::pid_t, libc::SIGINT);
            }
            #[cfg(not(unix))]
            {
                let _ = child.kill();
            }
            let deadline = Instant::now() + STOP_WAIT;
            let exited = loop {
                if child.try_wait().ok().flatten().is_some() {
                    break true;
                }
                if Instant::now() >= deadline {
                    break false;
                }
                thread::sleep(Duration::from_millis(50));
            };
            if !exited {
                log_line("recorder did not stop, killing it");
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Some(mut listener) = self.collector.take() {
            listener.close();
        }
        self.active_game = None;
        self.store.end();
    }
}

#[cfg(unix)]
extern "C" fn handle_stop_signal(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

pub fn watch(cfg: &Config) -> Result<()> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = cfg;
        anyhow::bail!(
            "Background recording (`pepite watch`) is currently Linux-only (uses gpu-screen-recorder). \
             Use `pepite open` to import and edit recordings on this platform."
        );
    }

    #[cfg(target_os = "linux")]
    {
        STOP_REQUESTED.store(false, Ordering::SeqCst);
        unsafe {
            libc::signal(libc::SIGTERM, handle_stop_signal as *const () as libc::sighandler_t);
            libc::signal(libc::SIGINT, handle_stop_signal as *const () as libc::sighandler_t);
        }
        let store = Store::new(cfg.sessions.clone());
        let mut rec = Recorder::new(cfg.clone(), store, game_running as fn(&str) -> bool, None);
        rec.start()?;
        while !STOP_REQUESTED.load(Ordering::SeqCst) {
            rec.tick();
            let until = Instant::now() + TICK;
            while Instant::now() < until && !STOP_REQUESTED.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(100));
            }
        }
        rec.stop();
        Ok(())
    }
}
