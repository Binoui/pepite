use super::{
    ffmpeg::{self, Mode},
    gameplay,
    games::Timelines,
    imports::Session,
    store::Part,
    time_util::{format_now_local_iso_secs, round_n},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, OpenOptions};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

pub const MAX_FILENAME: usize = 255;

pub fn valid_clip_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_FILENAME
        && !name.starts_with('.')
        && name.ends_with(".mp4")
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

pub fn regular_file_in(root: &Path, name: &str) -> Option<PathBuf> {
    if !valid_clip_name(name) {
        return None;
    }
    let p = root.join(name);
    let st = fs::symlink_metadata(&p).ok()?;
    if !st.file_type().is_file() {
        return None;
    }
    let resolved = fs::canonicalize(&p).ok()?;
    let resolved_root = fs::canonicalize(root).ok()?;
    (resolved.parent() == Some(resolved_root.as_path())).then_some(p)
}

fn mtime_ns(meta: &fs::Metadata) -> u128 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

fn slugify(label: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in label.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(ch);
        } else {
            dash = true;
        }
    }
    if out.is_empty() { "clip".into() } else { out }
}

pub struct Inbox {
    pub path: PathBuf,
    poster_locks: [Mutex<()>; 3],
}

impl Inbox {
    pub fn new(path: PathBuf) -> Self {
        Self { path, poster_locks: [Mutex::new(()), Mutex::new(()), Mutex::new(())] }
    }

    pub fn clip(&self, file: &str) -> Result<PathBuf> {
        regular_file_in(&self.path, file).context("no such clip")
    }

    pub fn show_in_folder(&self, file: &str) -> Result<()> {
        let clip = fs::canonicalize(self.clip(file)?)?;
        #[cfg(target_os = "linux")]
        {
            let uri = format!("file://{}", percent_encode_path(&clip));
            let arg = serde_json::to_string(&[uri])?;
            let status = Command::new("gdbus")
                .args([
                    "call",
                    "--session",
                    "--dest",
                    "org.freedesktop.FileManager1",
                    "--object-path",
                    "/org/freedesktop/FileManager1",
                    "--method",
                    "org.freedesktop.FileManager1.ShowItems",
                    &arg,
                    "",
                ])
                .output();
            match status {
                Ok(out) if out.status.success() => Ok(()),
                _ => bail!("Could not open the file manager. Your clip is at {}", clip.display()),
            }
        }
        #[cfg(target_os = "macos")]
        {
            let status = Command::new("open").arg("-R").arg(&clip).output();
            match status {
                Ok(out) if out.status.success() => Ok(()),
                _ => bail!("Could not open Finder. Your clip is at {}", clip.display()),
            }
        }
        #[cfg(target_os = "windows")]
        {
            let arg = format!("/select,{}", clip.display());
            let status = Command::new("explorer").arg(&arg).output();
            match status {
                Ok(_) => Ok(()),
                Err(_) => bail!("Could not open Explorer. Your clip is at {}", clip.display()),
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
        {
            bail!("Could not open the file manager. Your clip is at {}", clip.display());
        }
    }

    pub fn clips(&self) -> Vec<Map<String, Value>> {
        if !self.path.is_dir() {
            return Vec::new();
        }
        let Ok(root) = fs::canonicalize(&self.path) else { return Vec::new() };
        let Ok(read_dir) = fs::read_dir(&self.path) else { return Vec::new() };
        let mut entries: Vec<(u128, PathBuf)> = Vec::new();
        for entry in read_dir.flatten() {
            let p = entry.path();
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
            if !name.ends_with(".json") || name.starts_with('.') || name.ends_with(".pepite.json") {
                continue;
            }
            let Ok(st) = fs::symlink_metadata(&p) else { continue };
            if !st.file_type().is_file() {
                continue;
            }
            if fs::canonicalize(&p).ok().and_then(|r| r.parent().map(Path::to_path_buf)).as_deref()
                != Some(root.as_path())
            {
                continue;
            }
            entries.push((mtime_ns(&st), p));
        }
        entries.sort_by(|a, b| b.0.cmp(&a.0));

        let mut out = Vec::new();
        for (_, j) in entries {
            let Ok(text) = fs::read_to_string(&j) else { continue };
            let Ok(Value::Object(mut meta)) = serde_json::from_str::<Value>(&text) else { continue };
            let expected = j.with_extension("mp4");
            let expected_name = expected.file_name().and_then(|n| n.to_str());
            let file = meta.get("file").and_then(Value::as_str);
            if file.is_some() && file == expected_name && regular_file_in(&self.path, file.unwrap()).is_some()
            {
                meta.entry("mode").or_insert_with(|| json!(Mode::Fast.as_str()));
                out.push(meta);
            }
        }
        out
    }

    pub fn poster(&self, file: &str) -> Result<PathBuf> {
        let clip = self.clip(file)?;
        let folder = self.path.join(".posters");
        let out = folder.join(format!("{}.jpg", clip.file_name().unwrap_or_default().to_string_lossy()));
        let mut h = DefaultHasher::new();
        file.hash(&mut h);
        let slot = (h.finish() as usize) % self.poster_locks.len();
        let _guard = self.poster_locks[slot].lock().unwrap();
        if is_symlink(&folder) || is_symlink(&out) {
            bail!("no such poster");
        }
        if out.is_file()
            && let (Ok(out_m), Ok(clip_m)) = (fs::metadata(&out), fs::metadata(&clip))
            && mtime_ns(&out_m) >= mtime_ns(&clip_m)
        {
            return Ok(out);
        }
        fs::create_dir_all(&folder)?;
        let tmp = tempfile::Builder::new().prefix(".poster-").tempdir_in(&folder)?;
        let still = tmp.path().join("still.jpg");
        ffmpeg::still(&["-i".into(), clip.to_string_lossy().into_owned()], &still)?;
        fs::rename(&still, &out)?;
        Ok(out)
    }

    pub fn publish_clip(&self, video: &Path, day: &str, label: &str) -> Result<PathBuf> {
        let slug = slugify(label);
        let mut n = 1usize;
        loop {
            let path = self.path.join(format!("{day}_{slug}-{n}.mp4"));
            n += 1;
            let json_exists = fs::symlink_metadata(path.with_extension("json")).is_ok();
            let comp_exists = fs::symlink_metadata(path.with_extension("pepite.json")).is_ok();
            if json_exists || comp_exists {
                continue;
            }
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
            match fs::rename(video, &path) {
                Ok(()) => return Ok(path),
                Err(e) => {
                    let _ = fs::remove_file(&path);
                    return Err(e.into());
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn percent_encode_path(path: &Path) -> String {
    use std::fmt::Write;
    use std::os::unix::ffi::OsStrExt;
    let mut out = String::new();
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub start: f64,
    pub end: f64,
}

impl Range {
    pub fn session_times(self, session: &Session, part: &Part) -> Result<(f64, f64)> {
        ensure!(
            self.start.is_finite() && self.end.is_finite() && self.start >= 0.0 && self.start < self.end,
            "Choose valid start and end times."
        );
        ensure!(self.start < part.duration, "that part of the session isn't recorded yet");
        ensure!(self.end <= part.duration, "The clip extends beyond this part.");
        ensure!(self.end - self.start >= 0.5, "the clip is shorter than half a second");
        let clock = session.clock(Some(part));
        Ok((clock.session(self.start), clock.session(self.end)))
    }
}

fn origin(session: &Session, src: &Path) -> Result<f64> {
    if session.kind() != "hls" {
        return Ok(0.0);
    }
    let (video, start) = ffmpeg::video_times(src)?;
    Ok(video - start)
}

pub fn preview(session: &Session, part: &Part, marks: Range) -> Result<Range> {
    let (a, b) = marks.session_times(session, part)?;
    let footage = session.footage(a, b)?;
    let orig = origin(session, footage.path())?;
    let span = ffmpeg::copy_span(footage.path(), footage.offset + orig, b - a)?;
    Ok(Range { start: (marks.start + span.start).max(0.0), end: (marks.start + span.end).min(part.duration) })
}

pub fn clip_events(timelines: &Timelines, session: &Session, a: f64, b: f64, offset: f64) -> Vec<Value> {
    timelines
        .events(session, a, b)
        .into_iter()
        .map(|mut e| {
            let t = e.get("t").and_then(Value::as_f64).unwrap_or(0.0);
            e.insert("t".into(), json!(round_n(t + offset, 6)));
            Value::Object(e)
        })
        .collect()
}

pub fn write_sidecar(meta: &Map<String, Value>, clip: &Path) -> Result<()> {
    let mut data = serde_json::to_string_pretty(meta)?;
    data.push('\n');
    let target = clip.with_extension("json");
    let parent = target.parent().context("missing clip parent")?;
    let mut tmp = tempfile::Builder::new().prefix(".sidecar-").tempfile_in(parent)?;
    std::io::Write::write_all(&mut tmp, data.as_bytes())?;
    tmp.persist(&target).map_err(|e| e.error)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn export(
    inbox: &Inbox,
    timelines: &Timelines,
    session: &Session,
    part: &Part,
    marks: Range,
    label: &str,
    note: &str,
    mode: Mode,
) -> Result<Map<String, Value>> {
    let (a, b) = marks.session_times(session, part)?;
    fs::create_dir_all(&inbox.path)?;
    let (dst, offset) = {
        let footage = session.footage(a, b)?;
        let tmp = tempfile::Builder::new().prefix(".export-").tempdir_in(&inbox.path)?;
        let video = tmp.path().join("clip.mp4");
        let orig = origin(session, footage.path())?;
        let offset = ffmpeg::cut(footage.path(), footage.offset, b - a, &video, mode, orig)?;
        let dst = inbox.publish_clip(&video, session.day(), label)?;
        (dst, offset)
    };
    let file_name = dst.file_name().unwrap_or_default().to_string_lossy().into_owned();

    let mut meta = Map::new();
    meta.insert("file".into(), json!(file_name));
    meta.insert("session".into(), json!(session.name()));
    meta.insert("game".into(), json!(session.game()));
    meta.insert("part".into(), json!(part.index));
    meta.insert("mode".into(), json!(mode.as_str()));
    meta.insert("offset".into(), json!(round_n(offset, 6)));
    meta.insert("start".into(), json!(round_n(marks.start, 6)));
    meta.insert("end".into(), json!(round_n(marks.end, 6)));
    meta.insert("session_time".into(), json!(round_n(a, 6)));
    meta.insert("note".into(), json!(note));
    meta.insert("exported".into(), json!(format_now_local_iso_secs()));

    let events = clip_events(timelines, session, a, b, round_n(offset, 6));
    meta.insert("events".into(), Value::Array(events));
    if session.game() == "wow" {
        let _ = gameplay::publish(&dst, session, timelines, round_n(a, 6) - round_n(offset, 6));
    }
    write_sidecar(&meta, &dst)?;
    Ok(meta)
}

pub fn retag<'a, FS, FT>(inbox: &Inbox, session_for: FS, timeline_for: FT, companions: bool)
where
    FS: Fn(&str) -> Result<Session>,
    FT: Fn(&str) -> Option<&'a Timelines>,
{
    for mut meta in inbox.clips() {
        let game_val = meta.get("game").and_then(Value::as_str).unwrap_or("wow");
        if companions && game_val != "wow" {
            continue;
        }
        if !companions && meta.contains_key("events") {
            continue;
        }
        let Some(file) = meta.get("file").and_then(Value::as_str).map(str::to_owned) else { continue };
        let clip = inbox.path.join(&file);
        let result = (|| -> Result<Option<usize>> {
            let session_name = meta.get("session").and_then(Value::as_str).unwrap_or("");
            let session = session_for(session_name)?;
            let game_id = session.game();
            let timelines = timeline_for(&game_id).with_context(|| format!("unknown game '{game_id}'"))?;
            let start = meta.get("start").and_then(Value::as_f64).context("missing start")?;
            let end = meta.get("end").and_then(Value::as_f64).context("missing end")?;
            let a = match meta.get("session_time").and_then(Value::as_f64) {
                Some(v) => v,
                None => {
                    let part_idx = meta.get("part").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let part = session.part(part_idx)?;
                    session.clock(Some(&part)).session(start)
                }
            };
            let mode = match meta.get("mode").and_then(Value::as_str) {
                Some("exact") => Mode::Exact,
                Some("fast") => Mode::Fast,
                other => bail!("invalid mode {other:?}"),
            };
            let has_offset = meta.contains_key("offset");
            let mut offset = meta.get("offset").and_then(Value::as_f64).unwrap_or(0.0);
            if companions {
                if game_id != "wow" {
                    return Ok(None);
                }
                if mode == Mode::Fast && !has_offset {
                    bail!("the original Fast copy offset is unknown");
                }
                ensure!((a - offset).is_finite(), "invalid clip origin");
                if gameplay::publish(&clip, &session, timelines, a - offset)? {
                    println!("{file}: saved gameplay");
                }
                return Ok(None);
            }
            let length = end - start;
            if mode == Mode::Fast && !has_offset {
                offset = (ffmpeg::duration(&clip).unwrap_or(length) - length).max(0.0);
            }
            ensure!(offset.is_finite(), "invalid clip offset");
            let events = clip_events(timelines, &session, a, a + length, offset);
            let count = events.len();
            meta.insert("events".into(), Value::Array(events));
            write_sidecar(&meta, &clip)?;
            Ok(Some(count))
        })();
        match result {
            Ok(Some(count)) => println!("{file}: {count} events"),
            Ok(None) => {}
            Err(e) => println!("{file}: skipped ({e})"),
        }
    }
}
