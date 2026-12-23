use super::{
    export::{Inbox, regular_file_in, valid_clip_name},
    handoff::{HistoryEntry, format_description, history},
    montage::{self, Cut},
    time_util::format_now_utc_iso_micros,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;
use tempfile::NamedTempFile;
use uuid::Uuid;

fn valid_project_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_symlink(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

fn mtime_ns(meta: &fs::Metadata) -> u128 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct StoredProject {
    id: String,
    rev: u64,
    updated: String,
    title: String,
    format: String,
    brief: String,
    clips: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sequence: Option<Vec<Cut>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectData {
    pub id: String,
    pub rev: u64,
    pub updated: String,
    pub title: String,
    pub format: String,
    pub brief: String,
    pub clips: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sequence: Option<Vec<Cut>>,
    #[serde(default)]
    pub versions: Vec<String>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
}

fn validate_fields(title: &str, brief: &str, fmt: &str, clips: &[String]) -> Result<String> {
    let trimmed = title.trim();
    ensure!(
        !trimmed.is_empty() && title.chars().count() <= 200,
        "Enter a project name of up to 200 characters."
    );
    ensure!(brief.chars().count() <= 10_000, "Use up to 10,000 characters for the brief.");
    ensure!(format_description(fmt).is_some(), "Choose an edit format.");
    ensure!(!clips.is_empty() && clips.len() <= 50, "Choose between 1 and 50 clips.");
    let mut seen = HashSet::with_capacity(clips.len());
    for c in clips {
        ensure!(valid_clip_name(c), "Invalid clip filename.");
        ensure!(seen.insert(c.as_str()), "Choose each clip once.");
    }
    Ok(trimmed.to_owned())
}

fn versions(folder: &Path) -> Vec<String> {
    let renders = folder.join("renders");
    if is_symlink(&renders) || !renders.is_dir() {
        return Vec::new();
    }
    let Ok(read_dir) = fs::read_dir(&renders) else { return Vec::new() };
    let mut entries: Vec<(u128, String)> = Vec::new();
    for entry in read_dir.flatten() {
        let p = entry.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
        if name.ends_with(".mp4")
            && regular_file_in(&renders, name).is_some()
            && let Ok(st) = fs::metadata(&p)
        {
            entries.push((mtime_ns(&st), name.to_owned()));
        }
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    entries.into_iter().map(|(_, n)| n).collect()
}

fn write_atomic(path: &Path, data: &StoredProject) -> Result<()> {
    let parent = path.parent().context("missing project folder")?;
    let mut tmp = NamedTempFile::new_in(parent)?;
    let mut json = serde_json::to_string_pretty(data)?;
    json.push('\n');
    tmp.write_all(json.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub struct Studio {
    pub inbox: Arc<Inbox>,
    pub root: PathBuf,
    lock: Mutex<()>,
}

impl Studio {
    pub fn new(inbox: Arc<Inbox>) -> Arc<Self> {
        let root = inbox.path.join("studio");
        Arc::new(Self { inbox, root, lock: Mutex::new(()) })
    }

    fn read_stored(&self, project_id: &str) -> Result<StoredProject> {
        ensure!(valid_project_id(project_id), "Invalid project ID.");
        let folder = self.root.join(project_id);
        let path = folder.join("project.json");
        if is_symlink(&self.root) || is_symlink(&folder) || is_symlink(&path) || !path.is_file() {
            bail!("Project unavailable.");
        }
        let text = fs::read_to_string(&path).map_err(|_| anyhow::anyhow!("Cannot read this project."))?;
        let data: StoredProject =
            serde_json::from_str(&text).map_err(|_| anyhow::anyhow!("Cannot read this project."))?;
        if data.id != project_id || data.rev < 1 || data.updated.is_empty() {
            bail!("Cannot read this project.");
        }
        let title = validate_fields(&data.title, &data.brief, &data.format, &data.clips)
            .map_err(|_| anyhow::anyhow!("Cannot read this project."))?;
        let sequence = match data.sequence {
            Some(seq) => {
                let cuts = montage::validate_sequence(&seq)
                    .map_err(|_| anyhow::anyhow!("Cannot read this project."))?;
                if montage::clip_names(&cuts) != data.clips {
                    bail!("Cannot read this project.");
                }
                Some(cuts)
            }
            None => None,
        };
        Ok(StoredProject { title, sequence, ..data })
    }

    pub fn get(&self, project_id: &str) -> Result<ProjectData> {
        let data = self.read_stored(project_id)?;
        let folder = self.root.join(project_id);
        Ok(ProjectData {
            id: data.id,
            rev: data.rev,
            updated: data.updated,
            title: data.title,
            format: data.format,
            brief: data.brief,
            clips: data.clips,
            sequence: data.sequence,
            versions: versions(&folder),
            history: history(&folder),
        })
    }

    pub fn projects(&self) -> Vec<ProjectData> {
        if is_symlink(&self.root) || !self.root.is_dir() {
            return Vec::new();
        }
        let Ok(read_dir) = fs::read_dir(&self.root) else { return Vec::new() };
        let mut out = Vec::new();
        for entry in read_dir.flatten() {
            let name = entry.file_name();
            if let Some(id) = name.to_str()
                && valid_project_id(id)
                && let Ok(p) = self.get(id)
            {
                out.push(p);
            }
        }
        out.sort_by(|a, b| b.updated.cmp(&a.updated));
        out
    }

    fn check_revision(&self, project_id: &str, rev: u64) -> Result<StoredProject> {
        ensure!(rev >= 1, "Missing or invalid project revision.");
        let current = self.read_stored(project_id)?;
        if rev != current.rev {
            bail!("Another tab saved this project. Copy your changes before reloading.");
        }
        Ok(current)
    }

    pub fn save_montage(
        &self,
        id: Option<&str>,
        rev: Option<u64>,
        title: &str,
        format: &str,
        brief: Option<&str>,
        sequence: &[Cut],
    ) -> Result<ProjectData> {
        let cuts = montage::validate_sequence(sequence)?;
        let clips = montage::clip_names(&cuts);
        let validated_title = validate_fields(title, brief.unwrap_or(""), format, &clips)?;
        let media = montage::sources(&self.inbox, &clips)?;
        montage::check_ranges(&cuts, &media)?;

        let _guard = self.lock.lock().unwrap();
        if is_symlink(&self.root) {
            bail!("Invalid Studio directory.");
        }

        let (project_id, prev_rev, existing, final_brief) = if let Some(pid) = id {
            let current = self.check_revision(pid, rev.unwrap_or(0))?;
            let b = brief.map(str::to_owned).unwrap_or(current.brief);
            (pid.to_owned(), current.rev, current.clips, b)
        } else {
            ensure!(rev.is_none(), "Missing project ID.");
            (Uuid::new_v4().simple().to_string(), 0, Vec::new(), brief.unwrap_or("").to_owned())
        };

        let existing_set: HashSet<&str> = existing.iter().map(String::as_str).collect();
        for name in &clips {
            if !existing_set.contains(name.as_str()) {
                self.inbox.clip(name).map_err(|_| anyhow::anyhow!("Unknown clip: {name}"))?;
            }
        }

        let folder = self.root.join(&project_id);
        if prev_rev == 0 {
            fs::create_dir_all(folder.join("renders"))?;
        }
        let stored = StoredProject {
            id: project_id.clone(),
            rev: prev_rev + 1,
            updated: format_now_utc_iso_micros(),
            title: validated_title,
            format: format.to_owned(),
            brief: final_brief,
            clips,
            sequence: Some(cuts),
        };
        write_atomic(&folder.join("project.json"), &stored)?;
        self.get(&project_id)
    }

    pub fn render_montage(&self, project_id: &str, rev: u64) -> Result<String> {
        let project = self.check_revision(project_id, rev)?;
        let folder = self.root.join(project_id).join("renders");
        if is_symlink(&folder) || !folder.is_dir() {
            bail!("Invalid renders directory.");
        }
        let media = montage::sources(&self.inbox, &project.clips)?;
        let cuts = match project.sequence {
            Some(c) => c,
            None => {
                let raw: Vec<Cut> = project
                    .clips
                    .iter()
                    .map(|name| Cut { file: name.clone(), start: 0.0, end: media[name].duration })
                    .collect();
                montage::validate_sequence(&raw)?
            }
        };
        let tmp = tempfile::Builder::new().prefix(".render-").tempdir_in(&folder)?;
        let output = tmp.path().join("output.mp4");
        montage::encode(&cuts, &media, &output)?;
        let _guard = self.lock.lock().unwrap();
        self.check_revision(project_id, rev)?;
        if is_symlink(&folder) {
            bail!("Invalid renders directory.");
        }
        let name = format!("montage-r{rev}-{}.mp4", &Uuid::new_v4().simple().to_string()[..12]);
        fs::hard_link(&output, folder.join(&name))?;
        Ok(name)
    }

    pub fn render_path(&self, project_id: &str, file: &str) -> Result<PathBuf> {
        self.read_stored(project_id)?;
        let folder = self.root.join(project_id).join("renders");
        if !is_symlink(&folder)
            && let Some(path) = regular_file_in(&folder, file)
        {
            return Ok(path);
        }
        bail!("No such render.");
    }
}
