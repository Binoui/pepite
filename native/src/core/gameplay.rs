use super::{
    clip_format::{self, Anchors},
    ffmpeg,
    games::Timelines,
    hash::sha256_hex,
    imports::Session,
    time_util::round_n,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Companion {
    pub path: PathBuf,
    pub digest: String,
    pub clip: Map<String, Value>,
    pub anchors: Anchors,
}

impl Companion {
    pub fn summary(&self, start: f64, end: Option<f64>) -> Vec<String> {
        let end = end.unwrap_or_else(|| {
            self.clip.get("media").and_then(|v| v.get("duration")).and_then(Value::as_f64).unwrap_or(0.0)
        });
        clip_format::summary(&self.clip, &self.anchors, start, end)
    }
}

fn valid_label(value: &str) -> bool {
    let count = value.chars().count();
    count > 0 && count <= 100 && !value.trim().is_empty() && value.chars().all(|c| !c.is_control())
}

fn is_int(v: &Value) -> bool {
    !v.is_boolean() && (v.is_i64() || v.is_u64())
}

fn check_fields(doc: &Map<String, Value>) -> Result<()> {
    let context = doc.get("context").and_then(Value::as_object).context("missing context")?;
    let sources = doc.get("sources").and_then(Value::as_object).context("missing sources")?;
    let game = doc.get("game").and_then(Value::as_str).context("missing game")?;
    let zone = context.get("zone").and_then(Value::as_str).unwrap_or(game);
    ensure!(!sources.is_empty() && valid_label(zone), "invalid sources or zone");

    let players = context.get("players").and_then(Value::as_object).context("missing players")?;
    for (name, player) in players {
        ensure!(valid_label(name) && player.is_object(), "invalid player");
    }
    for (name, src_val) in sources {
        let src = src_val.as_object().context("invalid source")?;
        let scope = src.get("scope").and_then(Value::as_str).unwrap_or("");
        let kind = src.get("kind").and_then(Value::as_str).unwrap_or("");
        ensure!(
            valid_label(name)
                && !scope.trim().is_empty()
                && matches!(kind, "addon" | "combat_log" | "video" | "player"),
            "invalid source entry"
        );
    }
    for key in ["events", "states", "plays", "links"] {
        if let Some(v) = doc.get(key) {
            ensure!(v.is_array(), "expected list for {key}");
        }
    }
    if let Some(items) = context.get("items").and_then(Value::as_array) {
        for item in items {
            let name = item.get("name").and_then(Value::as_str).unwrap_or("");
            let sid = item.get("spell_id");
            ensure!(valid_label(name) && sid.is_some_and(is_int), "invalid item");
        }
    }
    if let Some(m_val) = context.get("match") {
        let m = m_val.as_object().context("invalid match")?;
        let src = m.get("source").and_then(Value::as_str).unwrap_or("");
        ensure!(sources.contains_key(src), "unknown match source");
        if let Some(res) = m.get("result") {
            ensure!(matches!(res.as_str(), Some("win" | "loss" | "draw")), "invalid match result");
        }
        for k in ["killing_blows", "deaths"] {
            if let Some(v) = m.get(k) {
                ensure!(is_int(v), "invalid match count");
            }
        }
    }

    let events = doc.get("events").and_then(Value::as_array).context("missing events")?;
    let states = doc.get("states").and_then(Value::as_array).context("missing states")?;
    for row_val in events.iter().chain(states.iter()) {
        let row = row_val.as_object().context("invalid row")?;
        let id = row.get("id").and_then(Value::as_str).unwrap_or("");
        let kind = row.get("type").and_then(Value::as_str).unwrap_or("");
        ensure!(valid_label(id) && valid_label(kind), "invalid row id or type");
        for k in ["spell", "interrupted", "broken_by", "flag", "team"] {
            if let Some(v) = row.get(k) {
                ensure!(v.as_str().is_some_and(valid_label), "invalid label in {k}");
            }
        }
        for k in ["before", "after", "spell_id", "target_hp"] {
            if let Some(v) = row.get(k) {
                ensure!(is_int(v), "invalid int in {k}");
            }
        }
        if let Some(v) = row.get("amount") {
            ensure!(!v.is_boolean() && v.as_f64().is_some_and(f64::is_finite), "invalid amount");
        }
        if matches!(kind, "flag_carry" | "flag_capture") {
            ensure!(row.contains_key("flag") && row.contains_key("actor"), "missing flag/actor");
        }
        if kind == "score_change" {
            ensure!(row.contains_key("team"), "missing team");
        }
    }
    for ev in events {
        ensure!(ev.get("type").and_then(Value::as_str) != Some("flag_carry"), "flag_carry in events");
    }
    for st in states {
        let kind = st.get("type").and_then(Value::as_str).unwrap_or("");
        ensure!(!clip_format::is_outcome(kind), "outcome in states");
        for k in ["active_before_clip", "open_at_end"] {
            if let Some(v) = st.get(k) {
                ensure!(v.as_bool() == Some(true), "expected true for {k}");
            }
        }
    }
    Ok(())
}

pub fn companion_path(clip: &Path) -> PathBuf {
    clip.with_extension("pepite.json")
}

pub fn for_edit(clip: &Path) -> Option<Companion> {
    let path = companion_path(clip);
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = opts.open(&path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.file_type().is_file() || meta.len() as usize > MAX_BYTES {
        return None;
    }
    let mut raw = Vec::new();
    file.by_ref().take((MAX_BYTES + 1) as u64).read_to_end(&mut raw).ok()?;
    if raw.len() > MAX_BYTES {
        return None;
    }
    let val: Value = serde_json::from_slice(&raw).ok()?;
    let doc = val.as_object()?.clone();
    let clip_name = clip.file_name()?.to_str()?;
    if doc.get("format").and_then(Value::as_str) != Some("pepite")
        || doc.get("version").and_then(Value::as_str) != Some("0.2")
        || doc.get("game").and_then(Value::as_str) != Some("wow")
        || doc.get("media").and_then(|v| v.get("file")).and_then(Value::as_str) != Some(clip_name)
    {
        return None;
    }
    check_fields(&doc).ok()?;
    let anchors = clip_format::index(&doc).ok()?;
    Some(Companion { path, digest: sha256_hex(&raw), clip: doc, anchors })
}

fn probe_media(clip: &Path) -> Result<Value> {
    let output = Command::new("ffprobe")
        .args(["-v", "error"])
        .args(ffmpeg::MP4_INPUT)
        .args([
            "-select_streams",
            "v:0",
            "-show_entries",
            "format=start_time,duration:stream=width,height,r_frame_rate,nb_frames",
            "-of",
            "json",
        ])
        .arg(clip)
        .output()
        .context("ffprobe failed")?;
    ensure!(output.status.success(), "ffprobe failed");
    let info: Value = serde_json::from_slice(&output.stdout)?;
    let container = info.get("format").and_then(Value::as_object).context("missing format")?;
    let start_time = container
        .get("start_time")
        .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()))
        .unwrap_or(0.0);
    let dur = container
        .get("duration")
        .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()))
        .context("missing duration")?;
    let duration = round_n(start_time + dur, 6);
    ensure!(duration.is_finite() && duration > 0.0, "Invalid clip duration");
    let streams = info.get("streams").and_then(Value::as_array).context("missing streams")?;
    ensure!(streams.len() == 1, "expected one video stream");
    let stream = streams[0].as_object().context("invalid stream")?;
    let mut media = Map::new();
    media.insert("file".into(), json!(clip.file_name().unwrap_or_default().to_string_lossy()));
    media.insert("duration".into(), json!(duration));
    media.insert("width".into(), stream.get("width").cloned().context("missing width")?);
    media.insert("height".into(), stream.get("height").cloned().context("missing height")?);
    if let Some(fps) = stream.get("r_frame_rate").and_then(Value::as_str)
        && fps != "0/0"
    {
        media.insert("fps".into(), json!(fps));
    }
    if let Some(frames) = stream.get("nb_frames").and_then(Value::as_str)
        && !frames.is_empty()
        && frames.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = frames.parse::<i64>()
    {
        media.insert("frames".into(), json!(n));
    }
    Ok(Value::Object(media))
}

const KEY_ORDER: &[&str] = &[
    "format",
    "version",
    "game",
    "media",
    "origin",
    "player",
    "context",
    "sources",
    "events",
    "states",
    "links",
    "plays",
    "generated_sha256",
];

fn encode(data: &Map<String, Value>) -> Vec<u8> {
    let mut ordered_keys: Vec<&String> = Vec::with_capacity(data.len());
    for &k in KEY_ORDER {
        if let Some((key, _)) = data.get_key_value(k) {
            ordered_keys.push(key);
        }
    }
    for key in data.keys() {
        if !KEY_ORDER.contains(&key.as_str()) {
            ordered_keys.push(key);
        }
    }
    let mut fields = Vec::with_capacity(ordered_keys.len());
    for key in ordered_keys {
        let value = &data[key];
        let encoded = if matches!(key.as_str(), "events" | "states")
            && let Some(arr) = value.as_array()
            && !arr.is_empty()
        {
            let rows: Vec<String> =
                arr.iter().map(|v| serde_json::to_string(v).unwrap_or_default()).collect();
            format!("[\n    {}\n  ]", rows.join(",\n    "))
        } else {
            serde_json::to_string(value).unwrap_or_default()
        };
        let k = serde_json::to_string(key).unwrap_or_default();
        fields.push(format!("  {k}: {encoded}"));
    }
    format!("{{\n{}\n}}\n", fields.join(",\n")).into_bytes()
}

fn previous_companion(path: &Path) -> Result<Option<Map<String, Value>>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !meta.file_type().is_file() {
        bail!("The companion is not a regular file");
    }
    let raw = fs::read(path)?;
    let val: Value = serde_json::from_slice(&raw)?;
    let Some(mut data) = val.as_object().cloned() else {
        bail!("Unrecognized companion");
    };
    let digest = data.remove("generated_sha256").and_then(|v| v.as_str().map(str::to_owned));
    if data.get("version").and_then(Value::as_str) != Some("0.2")
        || digest.as_deref() != Some(sha256_hex(&encode(&data)).as_str())
    {
        bail!("Keeping an edited or unrecognized companion");
    }
    Ok(Some(data))
}

pub fn publish(clip: &Path, session: &Session, timelines: &Timelines, start: f64) -> Result<bool> {
    let path = companion_path(clip);
    let previous = previous_companion(&path)?;
    let media = probe_media(clip)?;
    let origin = json!({"session": session.name(), "start": round_n(start, 6)});
    let dur = media.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
    let Some(data) = timelines.gameplay(session, round_n(start, 6), dur) else {
        return Ok(false);
    };

    let mut doc = Map::new();
    doc.insert("format".into(), json!("pepite"));
    doc.insert("version".into(), json!("0.2"));
    doc.insert("game".into(), json!(session.game()));
    doc.insert("media".into(), media);
    doc.insert("origin".into(), origin);
    for (k, v) in data {
        doc.insert(k, v);
    }

    if let Some(ref prev) = previous {
        if prev == &doc {
            return Ok(false);
        }
        for key in ["origin", "media", "player"] {
            if prev.get(key) != doc.get(key) {
                bail!("The recording or player changed");
            }
        }
        if prev.get("context").and_then(|v| v.get("match")).is_some()
            && doc.get("context").and_then(|v| v.get("match")).is_none()
        {
            bail!("Keeping the companion with earlier match data");
        }
        for key in ["events", "states"] {
            let prev_ids: std::collections::HashSet<&str> = prev
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|e| e.get("id").and_then(Value::as_str))
                .collect();
            let doc_ids: std::collections::HashSet<&str> = doc
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|e| e.get("id").and_then(Value::as_str))
                .collect();
            if !prev_ids.is_subset(&doc_ids) {
                bail!("Keeping the companion with earlier evidence");
            }
        }
    }

    let hash = sha256_hex(&encode(&doc));
    doc.insert("generated_sha256".into(), json!(hash));
    let encoded = encode(&doc);
    let parent = path.parent().context("missing parent")?;
    let tmp = tempfile::Builder::new().prefix(".gameplay-").tempdir_in(parent)?;
    let staged = tmp.path().join(path.file_name().unwrap_or_default());
    fs::write(&staged, &encoded)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&staged, fs::Permissions::from_mode(0o600));
    }
    if previous.is_none() {
        fs::hard_link(&staged, &path)?;
    } else if previous_companion(&path)? == previous {
        fs::rename(&staged, &path)?;
    } else {
        bail!("The companion changed during refresh");
    }
    Ok(true)
}
