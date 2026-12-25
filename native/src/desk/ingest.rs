use super::{Desk, Part, session_name};
use crate::ingest::{Anchor, CombatLog};
use anyhow::{Result, ensure};
use pepite_core::core::imports::read_log;
use std::path::Path;

impl Desk {
    pub(crate) fn in_recorder_session(&self, path: &Path) -> bool {
        self.inner.in_recorder_session(path)
    }

    pub(crate) fn relink_import(&self, part: Part, path: &Path) -> Result<Part> {
        self.inner.relink_import(part.name(), path)?;
        Ok(part)
    }

    pub(crate) fn import_video(&self, path: &Path) -> Result<Part> {
        let name = self.inner.import_video(path)?;
        ensure!(session_name(&name) && name.ends_with(".mp4"), "Invalid recording name.");
        Ok(Part { name, index: 0 })
    }

    pub(crate) fn preview_log(&self, part: Part, path: &Path) -> Result<CombatLog> {
        let preview = self.inner.preview_log(&part.name, path)?;
        let anchors = preview
            .anchors
            .into_iter()
            .map(|a| Anchor { index: a.index, clock: a.clock, text: a.text })
            .collect();
        Ok(CombatLog { part, path: path.to_owned(), sha256: preview.sha256, anchors })
    }

    pub(crate) fn attach_log(&self, log: CombatLog, index: usize, time: f64) -> Result<()> {
        // Reopen the path so the digest check also catches a rotated or replaced log.
        let raw = read_log(&log.path)?;
        self.inner.attach_log(&log.part.name, &raw, &log.sha256, index, time, "none")
    }

    pub(crate) fn adjust_log(&self, name: &str, revision: &str, video_t: f64) -> Result<()> {
        ensure!(session_name(name), "Invalid import name");
        self.inner.adjust_log(name, revision, video_t)
    }

    pub(crate) fn detach_log(&self, name: &str, revision: &str) -> Result<()> {
        ensure!(session_name(name), "Invalid import name");
        self.inner.detach_log(name, revision)
    }
}
