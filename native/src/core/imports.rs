use super::{
    clock::Clock,
    ffmpeg,
    games::wow::sync::{AnchorChoice, Pair, Snapshot, SyncInfo},
    hash::sha256_hex,
    store::{FILE_STEP, Footage, Part, StoreSession},
    time_util::format_now_local_session_stamp,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub const MKV_INPUT: &[&str] = &["-protocol_whitelist", "file", "-f", "matroska"];
pub const MAX_LOG_BYTES: usize = 64 << 20;

pub fn is_import_name(name: &str) -> bool {
    let Some((stamp, rest)) = name.split_at_checked(19) else { return false };
    let valid_stamp = stamp
        .bytes()
        .zip(b"0000-00-00_00-00-00")
        .all(|(b, e)| if *e == b'0' { b.is_ascii_digit() } else { b == *e });
    valid_stamp
        && rest.strip_prefix('_').and_then(|s| s.strip_suffix(".mp4")).is_some_and(|hex| {
            hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
}

fn is_valid_revision(rev: &str) -> bool {
    rev == "none"
        || (rev.len() == 32 && rev.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

fn check_recording(source: &Path, options: &[&str]) -> Result<()> {
    let output = Command::new("ffprobe")
        .args(["-v", "error"])
        .args(options)
        .args([
            "-show_entries",
            "format=duration:stream=codec_type,codec_name,width,height:stream_disposition=attached_pic",
            "-of",
            "json",
        ])
        .arg(source)
        .output()
        .context("Cannot read this recording. Choose a valid MP4 or MKV file.")?;
    if !output.status.success() {
        bail!("Cannot read this recording. Choose a valid MP4 or MKV file.");
    }
    let info: Value = serde_json::from_slice(&output.stdout)
        .context("Cannot read this recording. Choose a valid MP4 or MKV file.")?;
    let duration = info
        .pointer("/format/duration")
        .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()))
        .unwrap_or(0.0);
    if !duration.is_finite() || duration <= 0.0 {
        bail!("The recording has no usable duration.");
    }
    let streams = info.get("streams").and_then(Value::as_array).context("Cannot read the video track.")?;
    let mut tracks: Vec<(&str, &str)> = streams
        .iter()
        .map(|s| {
            (
                s.get("codec_type").and_then(Value::as_str).unwrap_or(""),
                s.get("codec_name").and_then(Value::as_str).unwrap_or(""),
            )
        })
        .collect();
    tracks.sort();
    let video = ("video", "h264");
    if tracks != vec![video] && tracks != vec![("audio", "aac"), video] {
        bail!("Choose one H.264 video track with at most one AAC audio track and no other tracks.");
    }
    let picture = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(Value::as_str) == Some("video"))
        .context("Cannot read the video track.")?;
    let attached = picture.pointer("/disposition/attached_pic").and_then(Value::as_i64).unwrap_or(0);
    let width = picture.get("width").and_then(Value::as_i64).unwrap_or(0);
    let height = picture.get("height").and_then(Value::as_i64).unwrap_or(0);
    if attached != 0 || width <= 0 || height <= 0 {
        bail!("Cannot read the video track.");
    }
    Ok(())
}

#[cfg(unix)]
fn free_bytes(dir: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let cpath = CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut stat) };
    if rc == 0 { Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64)) } else { None }
}

#[cfg(not(unix))]
fn free_bytes(_dir: &Path) -> Option<u64> {
    None
}

#[cfg(unix)]
struct FileLock {
    _file: File,
}

#[cfg(unix)]
impl FileLock {
    fn lock_exclusive(path: &Path) -> Result<Self> {
        use std::os::unix::io::AsRawFd;
        let file = File::open(path)?;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc != 0 {
            bail!("Could not lock recording metadata.");
        }
        Ok(Self { _file: file })
    }
}

#[cfg(not(unix))]
struct FileLock;

#[cfg(not(unix))]
impl FileLock {
    fn lock_exclusive(_path: &Path) -> Result<Self> {
        Ok(Self)
    }
}

#[derive(Clone)]
pub struct ImportedRecording {
    pub folder: PathBuf,
    pub name: String,
    pub path: PathBuf,
    pub label: String,
    pub sync_path: PathBuf,
    pub pair: Option<Arc<Pair>>,
    pub sync_error: String,
    thumb_slots: Arc<[Mutex<()>; 3]>,
}

impl ImportedRecording {
    fn load(folder: PathBuf, label: String, thumb_slots: Arc<[Mutex<()>; 3]>) -> Self {
        let name = format!("{}.mp4", folder.file_name().unwrap_or_default().to_string_lossy());
        let path = folder.join("video.mp4");
        let sync_path = folder.join("sync.json");
        let duration = ffmpeg::duration(&path).unwrap_or(0.0);
        let (pair, sync_error) = match load_sync(&sync_path, duration) {
            Ok(p) => (p.map(Arc::new), String::new()),
            Err(msg) => (None, msg),
        };
        Self { folder, name, path, label, sync_path, pair, sync_error, thumb_slots }
    }

    pub fn game(&self) -> String {
        if self.pair.is_some() { "wow".into() } else { "imported".into() }
    }

    pub fn day(&self) -> &str {
        &self.name[..10]
    }

    pub fn clock(&self, part: Option<&Part>) -> Clock {
        Clock::new(0.0, part.map_or(0.0, |p| p.offset), Vec::new())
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

    pub fn part(&self, index: usize) -> Result<Part> {
        self.parts().into_iter().nth(index).context("no such part")
    }

    pub fn thumb_times(&self, part: &Part) -> Vec<f64> {
        let count = (part.duration / FILE_STEP).floor() as usize + 1;
        (0..count).map(|i| i as f64 * FILE_STEP).collect()
    }

    pub fn thumb(&self, n: usize) -> Result<PathBuf> {
        let out = self.folder.join(format!("{n:05}.jpg"));
        if is_symlink(&out) {
            bail!("no such thumbnail");
        }
        if !out.is_file() {
            let _guard = self.thumb_slots[n % self.thumb_slots.len()].lock().unwrap();
            if !out.is_file() {
                let tmp = tempfile::Builder::new().prefix(".thumb-").tempdir_in(&self.folder)?;
                let still = tmp.path().join("still.jpg");
                let mut source = vec!["-ss".to_owned(), format!("{:.3}", n as f64 * FILE_STEP)];
                source.extend(ffmpeg::MP4_INPUT.iter().map(|s| (*s).to_owned()));
                source.extend(["-i".to_owned(), self.path.to_string_lossy().into_owned()]);
                ffmpeg::still(&source, &still)?;
                fs::rename(&still, &out)?;
            }
        }
        Ok(out)
    }

    pub fn sync_info(&self) -> Option<SyncInfo> {
        self.pair.as_ref().map(|p| p.info())
    }

    pub fn size(&self) -> u64 {
        fs::metadata(&self.path).map_or(0, |m| m.len())
    }
}

fn load_sync(sync_path: &Path, duration: f64) -> std::result::Result<Option<Pair>, String> {
    let err_msg = "Cannot read the saved WoW log. Choose the log again or trim by hand.".to_owned();
    let meta = match fs::symlink_metadata(sync_path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(err_msg),
    };
    if !meta.file_type().is_file() {
        return Err(err_msg);
    }
    let raw = fs::read(sync_path).map_err(|_| err_msg.clone())?;
    let data: Value = serde_json::from_slice(&raw).map_err(|_| err_msg.clone())?;
    let obj = data.as_object().ok_or_else(|| err_msg.clone())?;
    if obj.get("version").and_then(Value::as_i64) != Some(1) {
        return Err(err_msg);
    }
    let revision = obj.get("revision").and_then(Value::as_str).ok_or_else(|| err_msg.clone())?;
    if revision.len() != 32 || !revision.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
        return Err(err_msg);
    }
    let index = obj.get("index").and_then(Value::as_u64).ok_or_else(|| err_msg.clone())? as usize;
    let video_t = obj.get("video_t").and_then(Value::as_f64).ok_or_else(|| err_msg.clone())?;
    let snap_val = obj.get("snapshot").ok_or_else(|| err_msg.clone())?;
    let snapshot = Snapshot::restore(snap_val).map_err(|_| err_msg.clone())?;
    let pair =
        snapshot.match_frame(index, video_t, duration, Some(revision.to_owned())).map_err(|_| err_msg)?;
    Ok(Some(pair))
}

pub struct LogPreview {
    pub sha256: String,
    pub anchors: Vec<AnchorChoice>,
}

pub struct Imports {
    pub root: PathBuf,
    thumb_slots: Arc<[Mutex<()>; 3]>,
}

impl Imports {
    pub fn new(root: PathBuf) -> Self {
        Self { root, thumb_slots: Arc::new([Mutex::new(()), Mutex::new(()), Mutex::new(())]) }
    }

    pub fn add_from_path(&self, source_path: &Path) -> Result<ImportedRecording> {
        ensure!(source_path.is_file(), "Choose a regular file.");
        let label = source_path
            .file_name()
            .and_then(|n| n.to_str())
            .context("Choose a video with a UTF-8 filename.")?;
        let size = fs::metadata(source_path)?.len();
        ensure!(size > 0, "The selected file is empty.");
        self.stage_import(label, size, |dest| {
            fs::copy(source_path, dest).context("Cannot copy the selected recording.")?;
            Ok(())
        })
    }

    pub fn add_bytes(&self, label: &str, bytes: &[u8]) -> Result<ImportedRecording> {
        ensure!(!bytes.is_empty(), "The selected file is empty.");
        self.stage_import(label, bytes.len() as u64, |dest| {
            fs::write(dest, bytes)?;
            Ok(())
        })
    }

    fn stage_import<F>(&self, label: &str, size: u64, write_source: F) -> Result<ImportedRecording>
    where
        F: FnOnce(&Path) -> Result<()>,
    {
        let lower = label.to_lowercase();
        if label.chars().any(|c| c == '/' || c == '\\' || (c as u32) < 32)
            || (!lower.ends_with(".mp4") && !lower.ends_with(".mkv"))
        {
            bail!("Choose an MP4 or MKV filename.");
        }
        if is_symlink(&self.root) {
            bail!("The imports folder cannot be a symbolic link.");
        }
        fs::create_dir_all(&self.root)?;
        let remux = lower.ends_with(".mkv");
        let required = if remux { size.saturating_mul(2) } else { size };
        if let Some(free) = free_bytes(&self.root)
            && required > free
        {
            bail!("Not enough space for the recording");
        }

        let staging_dir = tempfile::Builder::new().prefix(".upload-").tempdir_in(&self.root)?;
        let staging = staging_dir.path();
        let video = staging.join("video.mp4");
        let source = if remux { staging.join("source.mkv") } else { video.clone() };
        write_source(&source)?;
        if remux {
            check_recording(&source, MKV_INPUT)?;
            let status = Command::new("ffmpeg")
                .args(["-v", "error", "-nostdin", "-xerror"])
                .args(MKV_INPUT)
                .arg("-i")
                .arg(&source)
                .args(["-map", "0", "-c", "copy", "-movflags", "+faststart"])
                .arg(&video)
                .stderr(Stdio::null())
                .status()
                .context("Cannot remux this MKV recording to MP4.")?;
            if !status.success() {
                bail!("Cannot remux this MKV recording to MP4.");
            }
            let _ = fs::remove_file(&source);
        }
        check_recording(&video, ffmpeg::MP4_INPUT)?;
        fs::write(staging.join("metadata.json"), serde_json::to_string(&json!({"label": label}))?)?;
        let folder =
            self.root.join(format!("{}_{}", format_now_local_session_stamp(), Uuid::new_v4().simple()));
        let kept_staging = staging_dir.keep();
        if let Err(e) = fs::rename(&kept_staging, &folder) {
            let _ = fs::remove_dir_all(&kept_staging);
            return Err(e.into());
        }
        Ok(ImportedRecording::load(folder, label.to_owned(), Arc::clone(&self.thumb_slots)))
    }

    pub fn get(&self, name: &str) -> Result<ImportedRecording> {
        if !is_import_name(name) || is_symlink(&self.root) {
            bail!("no such import");
        }
        let stem = name.strip_suffix(".mp4").unwrap_or(name);
        let folder = self.root.join(stem);
        let video = folder.join("video.mp4");
        let meta = folder.join("metadata.json");
        if is_symlink(&folder) || !is_regular_file(&video) || !is_regular_file(&meta) {
            bail!("no such import");
        }
        let raw = fs::read_to_string(&meta).map_err(|_| anyhow::anyhow!("no such import"))?;
        let data: Value = serde_json::from_str(&raw).map_err(|_| anyhow::anyhow!("no such import"))?;
        let label = data
            .get("label")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("no such import"))?
            .to_owned();
        Ok(ImportedRecording::load(folder, label, Arc::clone(&self.thumb_slots)))
    }

    pub fn sessions(&self) -> Vec<ImportedRecording> {
        if !self.root.is_dir() || is_symlink(&self.root) {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(&self.root) else { return Vec::new() };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let name = format!("{}.mp4", entry.file_name().to_string_lossy());
            if let Ok(rec) = self.get(&name) {
                out.push(rec);
            }
        }
        out
    }

    fn save_sync(&self, name: &str, pair: Option<&Pair>, revision: &str) -> Result<()> {
        if !is_valid_revision(revision) {
            bail!("Missing or invalid sync revision.");
        }
        let initial = self.get(name)?;
        let _lock = FileLock::lock_exclusive(&initial.folder.join("metadata.json"))?;
        let recording = self.get(name)?;
        let path = &recording.sync_path;
        if is_symlink(path) {
            bail!("The saved WoW log cannot be a symbolic link.");
        }
        let current_rev = recording.pair.as_deref().map_or("none", |p| p.revision.as_str());
        if current_rev != revision && (recording.pair.is_some() || pair.is_some()) {
            bail!("The sync changed. Reload the recording before editing it again.");
        }
        let Some(pair) = pair else {
            match fs::remove_file(path) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e.into()),
            }
        };
        let data = json!({
            "version": 1,
            "revision": pair.revision,
            "index": pair.index,
            "video_t": pair.video_t,
            "snapshot": pair.snapshot.to_json(),
        });
        let encoded = serde_json::to_vec(&data)?;
        let tmp = tempfile::Builder::new().prefix(".sync-").tempdir_in(&recording.folder)?;
        let staged = tmp.path().join("sync.json");
        {
            let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&staged)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&staged, fs::Permissions::from_mode(0o600));
            }
            f.write_all(&encoded)?;
            f.sync_all()?;
        }
        fs::rename(&staged, path)?;
        Ok(())
    }

    pub fn preview_log(&self, name: &str, log_path: &Path) -> Result<LogPreview> {
        let _ = self.get(name)?;
        ensure!(
            log_path.extension().is_some_and(|s| s.eq_ignore_ascii_case("txt")),
            "Choose a WoW combat log (.txt)."
        );
        ensure!(log_path.is_file(), "Choose a regular file.");
        let len = fs::metadata(log_path)?.len();
        ensure!(len > 0, "The selected file is empty.");
        ensure!(len as usize <= MAX_LOG_BYTES, "Choose a WoW combat log up to 64 MiB.");
        let raw = fs::read(log_path)?;
        self.preview_log_bytes(name, &raw)
    }

    pub fn preview_log_bytes(&self, name: &str, raw: &[u8]) -> Result<LogPreview> {
        let _ = self.get(name)?;
        ensure!(raw.len() <= MAX_LOG_BYTES, "Choose a WoW combat log up to 64 MiB.");
        let snapshot = Snapshot::parse_bytes(raw)?;
        let anchors = snapshot.choices();
        ensure!(!anchors.is_empty(), "No matching events found. Choose another log.");
        Ok(LogPreview { sha256: sha256_hex(raw), anchors })
    }

    pub fn attach_log(
        &self,
        name: &str,
        raw: &[u8],
        expected_sha256: &str,
        index: usize,
        video_t: f64,
        revision: &str,
    ) -> Result<()> {
        ensure!(raw.len() <= MAX_LOG_BYTES, "Choose a WoW combat log up to 64 MiB.");
        if sha256_hex(raw) != expected_sha256 {
            bail!("The combat log changed on disk. Choose the file again.");
        }
        let rec = self.get(name)?;
        let duration = rec.part(0)?.duration;
        let snapshot = Snapshot::parse_bytes(raw)?;
        let pair = snapshot.match_frame(index, video_t, duration, None)?;
        self.save_sync(name, Some(&pair), revision)
    }

    pub fn adjust_log(&self, name: &str, revision: &str, video_t: f64) -> Result<()> {
        let rec = self.get(name)?;
        let current = rec.pair.as_deref().context("No WoW log is attached to this recording.")?;
        let duration = rec.part(0)?.duration;
        let updated = current.snapshot.clone().match_frame(current.index, video_t, duration, None)?;
        self.save_sync(name, Some(&updated), revision)
    }

    pub fn detach_log(&self, name: &str, revision: &str) -> Result<()> {
        self.save_sync(name, None, revision)
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        let rec = self.get(name)?;
        let _lock = FileLock::lock_exclusive(&rec.folder.join("metadata.json"))?;
        let rec = self.get(name)?;
        fs::remove_dir_all(&rec.folder)?;
        Ok(())
    }
}

#[derive(Clone)]
pub enum Session {
    Store(StoreSession),
    Import(ImportedRecording),
}

impl Session {
    pub fn name(&self) -> &str {
        match self {
            Self::Store(s) => s.name(),
            Self::Import(s) => &s.name,
        }
    }

    pub fn day(&self) -> &str {
        match self {
            Self::Store(s) => s.day(),
            Self::Import(s) => s.day(),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Store(s) => s.kind(),
            Self::Import(_) => "mp4",
        }
    }

    pub fn game(&self) -> String {
        match self {
            Self::Store(s) => s.game(),
            Self::Import(s) => s.game(),
        }
    }

    pub fn live(&self) -> bool {
        match self {
            Self::Store(s) => s.live(),
            Self::Import(_) => false,
        }
    }

    pub fn kept(&self) -> bool {
        match self {
            Self::Store(s) => s.kept(),
            Self::Import(_) => false,
        }
    }

    pub fn is_imported(&self) -> bool {
        matches!(self, Self::Import(_))
    }

    pub fn clock(&self, part: Option<&Part>) -> Clock {
        match self {
            Self::Store(s) => s.clock(part),
            Self::Import(s) => s.clock(part),
        }
    }

    pub fn parts(&self) -> Vec<Part> {
        match self {
            Self::Store(s) => s.parts(),
            Self::Import(s) => s.parts(),
        }
    }

    pub fn part(&self, index: usize) -> Result<Part> {
        match self {
            Self::Store(s) => s.part(index),
            Self::Import(s) => s.part(index),
        }
    }

    pub fn tags(&self) -> Vec<f64> {
        match self {
            Self::Store(s) => s.tags(),
            Self::Import(_) => Vec::new(),
        }
    }

    pub fn events(&self) -> Arc<Vec<Value>> {
        match self {
            Self::Store(s) => s.events(),
            Self::Import(_) => Arc::new(Vec::new()),
        }
    }

    pub fn thumb_times(&self, part: &Part) -> Vec<f64> {
        match self {
            Self::Store(s) => s.thumb_times(part),
            Self::Import(s) => s.thumb_times(part),
        }
    }

    pub fn thumb(&self, n: usize) -> Result<PathBuf> {
        match self {
            Self::Store(s) => s.thumb(n),
            Self::Import(s) => s.thumb(n),
        }
    }

    pub fn media_path(&self, part: &Part) -> Result<PathBuf> {
        match self {
            Self::Store(s) => s.media_path(part),
            Self::Import(s) => Ok(s.path.clone()),
        }
    }

    pub fn footage(&self, a: f64, b: f64) -> Result<Footage> {
        match self {
            Self::Store(s) => s.footage(a, b),
            Self::Import(s) => Ok(Footage::direct(s.path.clone(), a)),
        }
    }

    pub fn pair(&self) -> Option<&Pair> {
        match self {
            Self::Store(_) => None,
            Self::Import(s) => s.pair.as_deref(),
        }
    }
}
