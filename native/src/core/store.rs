use super::{
    clock::{Clock, Step},
    ffmpeg,
    time_util::{
        format_local_session_stamp, format_now_local_iso_secs, now_epoch, parse_session_stamp, round_n,
    },
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::NamedTempFile;

mod retention;

pub const STEP_SIDE: usize = 3;
pub const STEP_WINDOW: usize = 2 * STEP_SIDE;
pub const FILE_STEP: f64 = 6.0;

fn session_stamp(name: &str) -> bool {
    let pattern = b"0000-00-00_00-00-00";
    name.len() == pattern.len()
        && name.bytes().zip(pattern).all(|(b, e)| if *e == b'0' { b.is_ascii_digit() } else { b == *e })
}

pub fn valid_session_name(name: &str) -> bool {
    session_stamp(name.strip_suffix(".mp4").unwrap_or(name))
}

pub fn valid_piece_name(name: &str) -> bool {
    name == "init.mp4" || numbered(name, "seg", ".m4s")
}

fn numbered(name: &str, prefix: &str, suffix: &str) -> bool {
    name.strip_prefix(prefix)
        .and_then(|s| s.strip_suffix(suffix))
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_event(event: &Value) -> bool {
    let Some(obj) = event.as_object() else { return false };
    let Some(kind) = obj.get("kind").and_then(Value::as_str) else { return false };
    let _ = kind;
    obj.get("at").and_then(Value::as_f64).is_some_and(f64::is_finite)
}

fn mtime_secs(meta: &fs::Metadata) -> Option<f64> {
    meta.modified().ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs_f64())
}

fn mtime_ns(meta: &fs::Metadata) -> u128 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub start: f64,
    pub length: f64,
    pub file: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub index: usize,
    pub first: usize,
    pub end: usize,
    pub offset: f64,
    pub duration: f64,
    pub live: bool,
}

impl Part {
    pub(crate) fn tag_times(&self, tags: &[f64]) -> impl Iterator<Item = f64> {
        let end = if self.live { f64::INFINITY } else { self.offset + self.duration };
        tags.iter().filter_map(move |&t| super::time_util::event_time(t, self.offset, end))
    }
}

pub struct Footage {
    path: PathBuf,
    pub offset: f64,
    _temp: Option<NamedTempFile>,
}

impl Footage {
    pub fn direct(path: PathBuf, offset: f64) -> Self {
        Self { path, offset, _temp: None }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

type PiecesCache = HashMap<String, ((u128, u64), (Arc<Vec<Piece>>, bool))>;
type ClockCache = HashMap<String, (Arc<Vec<Piece>>, Clock)>;
type EventsCache = HashMap<String, ((u128, u64), Arc<Vec<Value>>)>;

pub struct Store {
    pub root: PathBuf,
    pieces_cache: Mutex<PiecesCache>,
    clock_cache: Mutex<ClockCache>,
    events_cache: Mutex<EventsCache>,
    split_lock: Mutex<()>,
    keep_lock: Mutex<()>,
    thumb_slots: [Mutex<()>; 3],
}

impl Store {
    pub fn new(root: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            root,
            pieces_cache: Mutex::new(HashMap::new()),
            clock_cache: Mutex::new(HashMap::new()),
            events_cache: Mutex::new(HashMap::new()),
            split_lock: Mutex::new(()),
            keep_lock: Mutex::new(()),
            thumb_slots: [Mutex::new(()), Mutex::new(()), Mutex::new(())],
        })
    }

    pub fn live_name(&self) -> String {
        let path = self.root.join(".live");
        let max_len = "YYYY-MM-DD_HH-MM-SS\r\n".len() as u64;
        if !path.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() <= max_len) {
            return String::new();
        }
        let name = fs::read_to_string(path).unwrap_or_default();
        let name = name.trim();
        if session_stamp(name) { name.to_owned() } else { String::new() }
    }

    pub fn live(self: &Arc<Self>) -> Result<HlsSession> {
        let name = self.live_name();
        if name.is_empty() || !self.root.join(&name).symlink_metadata().is_ok_and(|m| m.is_dir()) {
            bail!("nothing is recording");
        }
        Ok(HlsSession { store: Arc::clone(self), name: name.clone(), path: self.root.join(name) })
    }

    pub fn get(self: &Arc<Self>, name: &str) -> Result<StoreSession> {
        if valid_session_name(name) {
            let p = self.root.join(name);
            let kind = p.symlink_metadata()?.file_type();
            if kind.is_dir()
                && session_stamp(name)
                && p.join("index.m3u8").symlink_metadata().is_ok_and(|m| m.is_file())
            {
                return Ok(StoreSession::Hls(HlsSession {
                    store: Arc::clone(self),
                    name: name.to_owned(),
                    path: p,
                }));
            }
            if kind.is_file() && name.ends_with(".mp4") {
                return Ok(StoreSession::File(FileSession {
                    store: Arc::clone(self),
                    name: name.to_owned(),
                    path: p,
                }));
            }
        }
        bail!("no such session")
    }

    pub(super) fn session_names(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.root) else { return Vec::new() };
        entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| valid_session_name(name))
            .collect()
    }

    pub fn sessions(self: &Arc<Self>) -> Vec<StoreSession> {
        let mut names = self.session_names();
        names.sort_by(|a, b| b.cmp(a));
        names.into_iter().filter_map(|name| self.get(&name).ok()).collect()
    }

    pub(super) fn ensure_idle(&self) -> Result<()> {
        let path = self.root.join(".live");
        match path.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
            Ok(_) => bail!(
                "{} is in use. Stop any previous recorder or choose another PEPITE_DIR.",
                path.display()
            ),
        }
    }

    pub fn begin(self: &Arc<Self>, game: &str) -> Result<HlsSession> {
        fs::create_dir_all(&self.root)?;
        self.ensure_idle()?;
        let mut ts = now_epoch() as i64;
        let (name, path) = loop {
            let name = format_local_session_stamp(ts);
            let path = self.root.join(&name);
            match fs::create_dir(&path) {
                Ok(()) => break (name, path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => ts += 1,
                Err(e) => return Err(e.into()),
            }
        };
        retention::mark(&path)?;
        writeln!(fs::File::create_new(path.join("game"))?, "{game}")?;
        let mut live = NamedTempFile::new_in(&self.root)?;
        writeln!(live, "{name}")?;
        live.persist_noclobber(self.root.join(".live"))?;
        Ok(HlsSession { store: Arc::clone(self), name, path })
    }

    pub fn end(&self) {
        let name = self.live_name();
        if !name.is_empty() && retention::owned(&self.root.join(name)) {
            let _ = fs::remove_file(self.root.join(".live"));
        }
    }

    pub fn finalize(&self) -> Vec<String> {
        let live = self.live_name();
        let mut closed = Vec::new();
        let Ok(entries) = fs::read_dir(&self.root) else { return closed };
        let mut dirs: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        dirs.sort();
        for d in dirs {
            let Some(name) = d.file_name().and_then(|n| n.to_str()) else { continue };
            if name.starts_with(retention::KEEP_PREFIX) {
                if let Ok(meta) = d.symlink_metadata()
                    && meta.is_dir()
                    && let Some(mt) = mtime_secs(&meta)
                    && now_epoch() - mt > 3600.0
                {
                    let _ = retention::remove(&d);
                }
            } else if session_stamp(name) && name != live && retention::finalize(&d).unwrap_or(false) {
                closed.push(name.to_owned());
            }
        }
        closed
    }

    pub fn retention_sizes(&self, sessions: &[StoreSession]) -> HashMap<String, u64> {
        let live = self.live_name();
        let mut kept: Vec<&StoreSession> = sessions.iter().filter(|s| s.kept()).collect();
        kept.sort_by(|a, b| a.name().cmp(b.name()));
        let living: Vec<&StoreSession> = sessions.iter().filter(|s| !s.kept() && s.name() == live).collect();
        let mut rest: Vec<&StoreSession> =
            sessions.iter().filter(|s| !s.kept() && s.name() != live).collect();
        rest.sort_by(|a, b| b.name().cmp(a.name()));

        let mut seen: HashSet<(u64, u64)> = HashSet::new();
        let mut out = HashMap::new();
        for s in kept.into_iter().chain(living).chain(rest) {
            let StoreSession::Hls(hls) = s else { continue };
            let Some(files) = retention::files(&hls.path) else { continue };
            let mut total = 0u64;
            for f in files {
                if let Ok(st) = f.symlink_metadata() {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::MetadataExt;
                        let key = (st.dev(), st.ino());
                        if seen.insert(key) {
                            total += st.len();
                        }
                    }
                    #[cfg(not(unix))]
                    {
                        total += st.len();
                    }
                }
            }
            out.insert(s.name().to_owned(), total);
        }
        out
    }

    pub fn keep(
        self: &Arc<Self>,
        session: &StoreSession,
        a: f64,
        b: f64,
        part: Option<&Part>,
    ) -> Result<HlsSession> {
        let StoreSession::Hls(hls) = session else {
            bail!("old single-file sessions cannot be kept");
        };
        let (pieces, _) = hls.pieces();
        let used: Vec<&Piece> = if b > a {
            pieces.iter().filter(|p| p.start + p.length > a && p.start < b).collect()
        } else {
            Vec::new()
        };
        if used.is_empty() || !used.iter().all(|p| valid_piece_name(&p.file)) {
            bail!("that part of the session isn't recorded yet");
        }
        let clock = hls.clock(None);
        let wall_start = clock.wall(used[0].start);
        let wall_end = clock.wall(used.last().unwrap().start + used.last().unwrap().length);

        let tmp = tempfile::Builder::new().prefix(retention::KEEP_PREFIX).tempdir_in(&self.root)?;
        let tmp_path = tmp.path();
        retention::mark(tmp_path)?;

        fs::hard_link(hls.path.join("init.mp4"), tmp_path.join("init.mp4"))?;
        let target_dur = used.iter().map(|p| p.length as i64 + 1).max().unwrap_or(7).max(7);
        let mut lines = vec![
            "#EXTM3U".to_owned(),
            "#EXT-X-VERSION:7".to_owned(),
            format!("#EXT-X-TARGETDURATION:{target_dur}"),
            "#EXT-X-MEDIA-SEQUENCE:0".to_owned(),
            "#EXT-X-PLAYLIST-TYPE:EVENT".to_owned(),
            "#EXT-X-INDEPENDENT-SEGMENTS".to_owned(),
            r#"#EXT-X-MAP:URI="init.mp4""#.to_owned(),
        ];
        for (i, p) in used.iter().enumerate() {
            let dst = format!("seg{i:05}.m4s");
            fs::hard_link(hls.path.join(&p.file), tmp_path.join(&dst))?;
            lines.push(format!("#EXTINF:{:.6},", p.length));
            lines.push(dst);
        }
        lines.push("#EXT-X-ENDLIST".to_owned());
        fs::write(tmp_path.join("index.m3u8"), lines.join("\n") + "\n")?;

        let game_file = hls.path.join("game");
        if game_file.is_file() {
            fs::write(tmp_path.join("game"), fs::read(&game_file)?)?;
        }
        let tags_file = hls.path.join("tags");
        if tags_file.is_file() {
            let stamps: Vec<f64> = fs::read_to_string(&tags_file)
                .unwrap_or_default()
                .split_whitespace()
                .filter_map(|x| x.parse::<f64>().ok())
                .filter(|s| (wall_start..wall_end).contains(s))
                .collect();
            if !stamps.is_empty() {
                let mut text = String::new();
                for s in stamps {
                    text.push_str(&format!("{s:.3}\n"));
                }
                fs::write(tmp_path.join("tags"), text)?;
            }
        }
        // Earlier CS2 events establish the map and round at the start of the kept footage.
        let events: Vec<Value> = hls
            .events()
            .iter()
            .filter(|e| e.get("at").and_then(Value::as_f64).is_some_and(|at| at < wall_end))
            .cloned()
            .collect();
        if !events.is_empty() {
            let mut text = String::new();
            for e in events {
                text.push_str(&serde_json::to_string(&e)?);
                text.push('\n');
            }
            fs::write(tmp_path.join("events.jsonl"), text)?;
        }

        let offset = part.map_or(0.0, |p| p.offset);
        let meta = serde_json::json!({
            "from": hls.name,
            "part": part.map_or(0, |p| p.index),
            "start": round_n(a - offset, 3),
            "end": round_n(b - offset, 3),
            "kept": format_now_local_iso_secs(),
        });
        fs::write(tmp_path.join("keep"), serde_json::to_string_pretty(&meta)? + "\n")?;

        let _guard = self.keep_lock.lock().unwrap();
        let mut ts = wall_start.round() as i64;
        let name = loop {
            let candidate = format_local_session_stamp(ts);
            let dst = self.root.join(&candidate);
            match dst.symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    fs::rename(tmp.path(), &dst)?;
                    let _ = tmp.keep();
                    break candidate;
                }
                Err(e) => return Err(e.into()),
                Ok(_) => ts += 1,
            }
        };
        Ok(HlsSession { store: Arc::clone(self), name: name.clone(), path: self.root.join(name) })
    }

    pub fn prune(self: &Arc<Self>, cap: u64) -> Vec<String> {
        let live = self.live_name();
        let mut sessions = self.sessions();
        sessions.sort_by(|a, b| a.name().cmp(b.name()));
        let sizes = self.retention_sizes(&sessions);
        let mut total: u64 = sizes.values().sum();
        let mut gone = Vec::new();
        for s in sessions {
            if total <= cap {
                break;
            }
            if let StoreSession::Hls(hls) = s
                && let Some(&size) = sizes.get(&hls.name)
                && hls.name != live
                && !hls.kept()
            {
                if let Err(e) = hls.delete() {
                    // A partial deletion invalidates the remaining byte count.
                    eprintln!("Could not rotate {}. {e}", hls.name);
                    break;
                }
                total = total.saturating_sub(size);
                gone.push(hls.name);
            }
        }
        gone
    }

    pub fn ensure_thumb(&self, out: &Path, source: &[String], slot_key: usize) -> Result<PathBuf> {
        if out.exists() {
            return Ok(out.to_path_buf());
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let _guard = self.thumb_slots[slot_key % self.thumb_slots.len()].lock().unwrap();
        if !out.exists() {
            ffmpeg::still(source, out)?;
        }
        Ok(out.to_path_buf())
    }
}

pub fn room(
    sizes: &HashMap<String, u64>,
    live: &str,
    cap: u64,
    kept: &HashSet<String>,
) -> HashMap<String, u64> {
    let used: u64 = sizes.values().sum();
    let mut names: Vec<&String> = sizes.keys().collect();
    names.sort();
    let mut out = HashMap::new();
    let mut older = 0u64;
    for name in names {
        if name != live && !kept.contains(name) {
            let left = (cap as i128 - used as i128 + older as i128).max(0) as u64;
            out.insert(name.clone(), left);
            older += sizes[name];
        }
    }
    out
}

#[derive(Clone)]
pub enum StoreSession {
    Hls(HlsSession),
    File(FileSession),
}

impl StoreSession {
    pub fn name(&self) -> &str {
        match self {
            Self::Hls(s) => &s.name,
            Self::File(s) => &s.name,
        }
    }

    pub fn day(&self) -> &str {
        &self.name()[..10]
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Hls(_) => "hls",
            Self::File(_) => "mp4",
        }
    }

    pub fn game(&self) -> String {
        match self {
            Self::Hls(s) => s.game(),
            Self::File(_) => "wow".into(),
        }
    }

    pub fn live(&self) -> bool {
        match self {
            Self::Hls(s) => s.live(),
            Self::File(_) => false,
        }
    }

    pub fn kept(&self) -> bool {
        match self {
            Self::Hls(s) => s.kept(),
            Self::File(_) => false,
        }
    }

    pub fn unkeep(&self) -> Result<()> {
        if let Self::Hls(s) = self {
            s.unkeep()?;
        }
        Ok(())
    }

    pub fn clock(&self, part: Option<&Part>) -> Clock {
        match self {
            Self::Hls(s) => s.clock(part),
            Self::File(s) => s.clock(part),
        }
    }

    pub fn parts(&self) -> Vec<Part> {
        match self {
            Self::Hls(s) => s.parts(),
            Self::File(s) => s.parts(),
        }
    }

    pub fn part(&self, index: usize) -> Result<Part> {
        self.parts().into_iter().nth(index).context("no such part")
    }

    pub fn tags(&self) -> Vec<f64> {
        match self {
            Self::Hls(s) => s.tags(),
            Self::File(_) => Vec::new(),
        }
    }

    pub fn events(&self) -> Arc<Vec<Value>> {
        match self {
            Self::Hls(s) => s.events(),
            Self::File(_) => Arc::new(Vec::new()),
        }
    }

    pub fn thumb_times(&self, part: &Part) -> Vec<f64> {
        match self {
            Self::Hls(s) => s.thumb_times(part),
            Self::File(s) => s.thumb_times(part),
        }
    }

    pub fn thumb(&self, n: usize) -> Result<PathBuf> {
        match self {
            Self::Hls(s) => s.thumb(n),
            Self::File(s) => s.thumb(n),
        }
    }

    pub fn media_path(&self, part: &Part) -> Result<PathBuf> {
        match self {
            Self::Hls(s) => s.media_path(part),
            Self::File(s) => Ok(s.path.clone()),
        }
    }

    pub fn footage(&self, a: f64, b: f64) -> Result<Footage> {
        match self {
            Self::Hls(s) => s.footage(a, b),
            Self::File(s) => Ok(Footage { path: s.path.clone(), offset: a, _temp: None }),
        }
    }

    pub(crate) fn uncapped_size(&self) -> u64 {
        match self {
            Self::File(s) => s.path.symlink_metadata().map_or(0, |m| m.len()),
            Self::Hls(s) => fs::read_dir(&s.path)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| entry.metadata().ok())
                .filter(|m| m.is_file())
                .map(|m| m.len())
                .sum(),
        }
    }
}

#[derive(Clone)]
pub struct HlsSession {
    pub store: Arc<Store>,
    pub name: String,
    pub path: PathBuf,
}

impl HlsSession {
    pub fn named_at(&self) -> f64 {
        parse_session_stamp(&self.name).unwrap_or(0.0)
    }

    pub fn game(&self) -> String {
        fs::read_to_string(self.path.join("game"))
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "wow".into())
    }

    pub fn live(&self) -> bool {
        self.name == self.store.live_name()
    }

    pub fn kept(&self) -> bool {
        self.path.join("keep").is_file()
    }

    pub fn unkeep(&self) -> Result<()> {
        ensure!(retention::files(&self.path).is_some(), "This recording is outside automatic rotation.");
        fs::remove_file(self.path.join("keep"))?;
        Ok(())
    }

    pub fn pieces(&self) -> (Arc<Vec<Piece>>, bool) {
        let playlist = self.path.join("index.m3u8");
        let Ok(st) = fs::metadata(&playlist) else {
            return (Arc::new(Vec::new()), false);
        };
        let key = (mtime_ns(&st), st.len());
        if let Ok(cache) = self.store.pieces_cache.lock()
            && let Some((cached_key, res)) = cache.get(&self.name)
            && *cached_key == key
        {
            return (Arc::clone(&res.0), res.1);
        }
        let Ok(text) = fs::read_to_string(&playlist) else {
            return (Arc::new(Vec::new()), false);
        };
        let lines: Vec<&str> = text.lines().collect();
        let mut out = Vec::new();
        let mut t = 0.0;
        for i in 0..lines.len().saturating_sub(1) {
            if let Some(rest) = lines[i].strip_prefix("#EXTINF:")
                && let Ok(length) = rest.split(',').next().unwrap_or("").parse::<f64>()
            {
                out.push(Piece { start: t, length, file: lines[i + 1].trim().to_owned() });
                t += length;
            }
        }
        let closed = text.contains("#EXT-X-ENDLIST");
        let arc = Arc::new(out);
        if let Ok(mut cache) = self.store.pieces_cache.lock() {
            cache.insert(self.name.clone(), (key, (Arc::clone(&arc), closed)));
        }
        (arc, closed)
    }

    pub fn events(&self) -> Arc<Vec<Value>> {
        let path = self.path.join("events.jsonl");
        let Ok(st) = fs::metadata(&path) else {
            if let Ok(mut cache) = self.store.events_cache.lock() {
                cache.remove(&self.name);
            }
            return Arc::new(Vec::new());
        };
        let key = (mtime_ns(&st), st.len());
        if let Ok(cache) = self.store.events_cache.lock()
            && let Some((cached_key, res)) = cache.get(&self.name)
            && *cached_key == key
        {
            return Arc::clone(res);
        }
        let Ok(raw) = fs::read(&path) else {
            return Arc::new(Vec::new());
        };
        let mut events = Vec::new();
        for line in raw.split(|&b| b == b'\n') {
            if line.is_empty() {
                continue;
            }
            if let Ok(val) = serde_json::from_slice::<Value>(line)
                && valid_event(&val)
            {
                events.push(val);
            }
        }
        let arc = Arc::new(events);
        if let Ok(mut cache) = self.store.events_cache.lock() {
            cache.insert(self.name.clone(), (key, Arc::clone(&arc)));
        }
        arc
    }

    pub fn add_events(&self, events: &[Value]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        if !events.iter().all(valid_event) {
            bail!("events must have a kind and a finite time");
        }
        let mut data = String::new();
        for e in events {
            data.push_str(&serde_json::to_string(e)?);
            data.push('\n');
        }
        let mut file = OpenOptions::new().create(true).append(true).open(self.path.join("events.jsonl"))?;
        file.write_all(data.as_bytes())?;
        Ok(())
    }

    fn origin_from_mtime(&self, piece: &Piece, named: f64) -> Option<f64> {
        if !valid_piece_name(&piece.file) || piece.file == "init.mp4" {
            return None;
        }
        let st = fs::symlink_metadata(self.path.join(&piece.file)).ok()?;
        if !st.is_file() {
            return None;
        }
        let origin = mtime_secs(&st)? - (piece.start + piece.length);
        ((origin - named).abs() < 30.0).then_some(origin)
    }

    pub fn clock(&self, part: Option<&Part>) -> Clock {
        let named = self.named_at();
        let offset = part.map_or(0.0, |p| p.offset);
        let (pieces, _) = self.pieces();
        let Some(start) = pieces.first().and_then(|p| self.origin_from_mtime(p, named)) else {
            return Clock::new(named, offset, Vec::new());
        };
        if self.game() != "wow" {
            return Clock::new(start, offset, Vec::new());
        }

        let mut first = 0usize;
        let mut steps = Vec::new();
        if let Ok(cache) = self.store.clock_cache.lock()
            && let Some((prev, cached)) = cache.get(&self.name)
            && cached.start == start
        {
            if Arc::ptr_eq(prev, &pieces) {
                return Clock::new(start, offset, cached.steps.clone());
            }
            if prev.len() < pieces.len() && pieces[..prev.len()] == prev[..] {
                first = (prev.len() + 1).saturating_sub(STEP_WINDOW);
                steps = cached.steps.clone();
            }
        }
        steps.extend(self.detect_steps(&pieces, first, named));
        if let Ok(mut cache) = self.store.clock_cache.lock() {
            cache.insert(self.name.clone(), (Arc::clone(&pieces), Clock::new(start, 0.0, steps.clone())));
        }
        Clock::new(start, offset, steps)
    }

    fn detect_steps(&self, pieces: &[Piece], first: usize, named: f64) -> Vec<Step> {
        let mut samples = Vec::with_capacity(STEP_WINDOW);
        let mut out = Vec::new();
        for (i, piece) in pieces.iter().enumerate().skip(first) {
            let Some(origin) = self.origin_from_mtime(piece, named) else {
                samples.clear();
                continue;
            };
            if samples.len() == STEP_WINDOW {
                samples.remove(0);
            }
            samples.push(origin);
            if samples.len() < STEP_WINDOW {
                continue;
            }
            let before = &samples[..STEP_SIDE];
            let after = &samples[STEP_SIDE..];
            let spread = |s: &[f64]| {
                s.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                    - s.iter().copied().fold(f64::INFINITY, f64::min)
            };
            if spread(before) > 0.1 || spread(after) > 0.1 {
                continue;
            }
            let delta = median3(after) - median3(before);
            let target = &pieces[i + 1 - STEP_SIDE];
            if delta.abs() >= 0.25 && delta.abs() < target.length / 2.0 {
                out.push(Step {
                    session_start: target.start,
                    session_end: target.start + target.length,
                    wall_delta: delta,
                });
            }
        }
        out
    }

    pub fn splits(&self) -> Vec<usize> {
        let Ok(text) = fs::read_to_string(self.path.join("splits")) else { return Vec::new() };
        let mut vals: Vec<usize> =
            text.split_whitespace().filter_map(|x| x.parse::<usize>().ok()).filter(|&n| n > 0).collect();
        vals.sort_unstable();
        vals.dedup();
        vals
    }

    pub fn parts(&self) -> Vec<Part> {
        let (pieces, closed) = self.pieces();
        let live = self.live();
        let mut bounds = vec![0usize];
        for s in self.splits() {
            if s < pieces.len() || live {
                bounds.push(s);
            }
        }
        bounds.push(pieces.len());
        let mut out = Vec::new();
        for k in 0..bounds.len() - 1 {
            let first = bounds[k];
            let end = bounds[k].max(bounds[k + 1]);
            let is_live = live && !closed && k == bounds.len() - 2;
            if end <= first && !is_live {
                continue;
            }
            let offset = if first < pieces.len() {
                pieces[first].start
            } else {
                pieces.last().map_or(0.0, |p| p.start + p.length)
            };
            let duration: f64 =
                pieces[first.min(pieces.len())..end.min(pieces.len())].iter().map(|p| p.length).sum();
            out.push(Part { index: out.len(), first, end, offset, duration, live: is_live });
        }
        out
    }

    pub fn split(&self) -> Result<Part> {
        let _guard = self.store.split_lock.lock().unwrap();
        let at = self.pieces().0.len();
        let old = self.splits();
        if at == 0 || old.last().is_some_and(|&last| last >= at) {
            bail!("a new part just started");
        }
        let mut f = OpenOptions::new().create(true).append(true).open(self.path.join("splits"))?;
        writeln!(f, "{at}")?;
        self.parts().into_iter().last().context("could not read new part")
    }

    pub fn tags(&self) -> Vec<f64> {
        let Ok(text) = fs::read_to_string(self.path.join("tags")) else { return Vec::new() };
        let stamps: Option<Vec<f64>> = text.split_whitespace().map(|x| x.parse::<f64>().ok()).collect();
        let Some(stamps) = stamps else { return Vec::new() };
        let clock = self.clock(None);
        let mut out: Vec<f64> = stamps.into_iter().map(|s| round_n(clock.of_wall(s), 6)).collect();
        out.sort_by(f64::total_cmp);
        out
    }

    pub fn tag(&self, wall: f64) -> Result<()> {
        let mut f = OpenOptions::new().create(true).append(true).open(self.path.join("tags"))?;
        writeln!(f, "{wall:.3}")?;
        Ok(())
    }

    fn delete(&self) -> std::io::Result<()> {
        retention::remove(&self.path)?;
        if let Ok(mut c) = self.store.pieces_cache.lock() {
            c.remove(&self.name);
        }
        if let Ok(mut c) = self.store.clock_cache.lock() {
            c.remove(&self.name);
        }
        if let Ok(mut c) = self.store.events_cache.lock() {
            c.remove(&self.name);
        }
        Ok(())
    }

    pub fn playlist(&self, part: &Part) -> String {
        let (pieces, _) = self.pieces();
        let target = pieces.iter().map(|p| p.length as i64 + 1).max().unwrap_or(7).max(7);
        let mut lines = vec![
            "#EXTM3U".to_owned(),
            "#EXT-X-VERSION:7".to_owned(),
            format!("#EXT-X-TARGETDURATION:{target}"),
            format!("#EXT-X-MEDIA-SEQUENCE:{}", part.first),
            "#EXT-X-PLAYLIST-TYPE:EVENT".to_owned(),
            "#EXT-X-INDEPENDENT-SEGMENTS".to_owned(),
            r#"#EXT-X-MAP:URI="init.mp4""#.to_owned(),
        ];
        for p in &pieces[part.first.min(pieces.len())..part.end.min(pieces.len())] {
            lines.push(format!("#EXTINF:{:.6},", p.length));
            lines.push(p.file.clone());
        }
        if !part.live {
            lines.push("#EXT-X-ENDLIST".to_owned());
        }
        lines.join("\n") + "\n"
    }

    /// Direct local playlist path for `libmpv` playback without an HTTP server.
    pub fn media_path(&self, part: &Part) -> Result<PathBuf> {
        let parts = self.parts();
        if part.index == 0 && parts.len() == 1 && part.first == 0 {
            return Ok(self.path.join("index.m3u8"));
        }
        let target = self.path.join(format!(".part{}.m3u8", part.index));
        let content = self.playlist(part);
        let mut tmp = NamedTempFile::new_in(&self.path)?;
        tmp.write_all(content.as_bytes())?;
        tmp.persist(&target).map_err(|e| e.error)?;
        Ok(target)
    }

    pub fn thumb_times(&self, part: &Part) -> Vec<f64> {
        let (pieces, _) = self.pieces();
        pieces[part.first.min(pieces.len())..part.end.min(pieces.len())]
            .iter()
            .map(|p| p.start - part.offset)
            .collect()
    }

    pub fn thumb(&self, n: usize) -> Result<PathBuf> {
        let piece = self.path.join(format!("seg{n:05}.m4s"));
        if !piece.exists() {
            bail!("Missing segment {}", piece.display());
        }
        let out = self.path.join("thumbs").join(format!("{n:05}.jpg"));
        let concat = format!("concat:{}|{}", self.path.join("init.mp4").display(), piece.display());
        self.store.ensure_thumb(&out, &["-i".into(), concat], n)
    }

    pub fn footage(&self, a: f64, b: f64) -> Result<Footage> {
        let (pieces, _) = self.pieces();
        let used: Vec<&Piece> = pieces.iter().filter(|p| p.start + p.length > a && p.start < b).collect();
        if used.is_empty() || !used.iter().all(|p| valid_piece_name(&p.file)) {
            bail!("that part of the session isn't recorded yet");
        }
        let mut tmp = tempfile::Builder::new().prefix(".export-").suffix(".mp4").tempfile_in(&self.path)?;
        for file in std::iter::once("init.mp4").chain(used.iter().map(|p| p.file.as_str())) {
            let mut input = fs::File::open(self.path.join(file))?;
            std::io::copy(&mut input, tmp.as_file_mut())?;
        }
        tmp.flush()?;
        let path = tmp.path().to_path_buf();
        Ok(Footage { path, offset: a - used[0].start, _temp: Some(tmp) })
    }
}

#[derive(Clone)]
pub struct FileSession {
    pub store: Arc<Store>,
    pub name: String,
    pub path: PathBuf,
}

impl FileSession {
    pub fn named_at(&self) -> f64 {
        parse_session_stamp(&self.name).unwrap_or(0.0)
    }

    pub fn clock(&self, part: Option<&Part>) -> Clock {
        Clock::new(self.named_at(), part.map_or(0.0, |p| p.offset), Vec::new())
    }

    pub fn parts(&self) -> Vec<Part> {
        vec![Part {
            index: 0,
            first: 0,
            end: 0,
            offset: 0.0,
            duration: ffmpeg::duration(&self.path).unwrap_or(0.0),
            live: false,
        }]
    }

    pub fn thumb_times(&self, part: &Part) -> Vec<f64> {
        let count = (part.duration / FILE_STEP).floor() as usize + 1;
        (0..count).map(|i| i as f64 * FILE_STEP).collect()
    }

    pub fn thumb(&self, n: usize) -> Result<PathBuf> {
        let out = self.store.root.join(".thumbs").join(&self.name).join(format!("{n:05}.jpg"));
        let source = vec![
            "-ss".into(),
            format!("{:.3}", n as f64 * FILE_STEP),
            "-i".into(),
            self.path.to_string_lossy().into_owned(),
        ];
        self.store.ensure_thumb(&out, &source, n)
    }
}

fn median3(slice: &[f64]) -> f64 {
    let mut v = slice.to_vec();
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

#[allow(dead_code)]
fn _touch_system_time() -> SystemTime {
    SystemTime::now()
}
