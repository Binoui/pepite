use super::{Desk, Part, session_name};
use crate::ingest::{Anchor, CombatLog};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{fmt::Write, fs::File, io::Seek, path::Path};

fn video_label(path: &Path) -> Result<String> {
    let name = path.file_name().and_then(|n| n.to_str()).context("Choose a video with a UTF-8 filename.")?;
    let extension = path.extension().and_then(|s| s.to_str()).unwrap_or_default();
    ensure!(
        extension.eq_ignore_ascii_case("mp4") || extension.eq_ignore_ascii_case("mkv"),
        "Choose an MP4 or MKV recording."
    );
    let mut label = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            label.push(b as char);
        } else {
            write!(label, "%{b:02X}")?;
        }
    }
    Ok(label)
}

fn open_file(path: &Path) -> Result<File> {
    ensure!(path.is_file(), "Choose a regular file.");
    let file = File::open(path).context("Cannot open the selected file.")?;
    ensure!(file.metadata()?.len() > 0, "The selected file is empty.");
    Ok(file)
}

impl Desk {
    fn upload<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: &str,
        file: &File,
        headers: &[(&str, &str)],
    ) -> Result<T> {
        #[derive(Deserialize)]
        struct Failure {
            error: String,
        }

        let mut request = self
            .http
            .post(format!("{}/api/{endpoint}", self.origin))
            .config()
            .timeout_global(None)
            .build()
            .header("Content-Type", "application/octet-stream");
        for &(name, value) in headers {
            request = request.header(name, value);
        }
        let mut response =
            request.send(file).context("Lost contact with Pépite. Check the Library before retrying.")?;
        if !response.status().is_success() {
            let failure: Failure = response.body_mut().read_json()?;
            bail!("{}", failure.error);
        }
        Ok(response.body_mut().with_config().limit(64 << 20).read_json()?)
    }

    pub(crate) fn import_video(&self, path: &Path) -> Result<Part> {
        #[derive(Deserialize)]
        struct Imported {
            name: String,
        }
        let label = video_label(path)?;
        let Imported { name } = self.upload("import", &open_file(path)?, &[("X-Pepite-Filename", &label)])?;
        ensure!(session_name(&name) && name.ends_with(".mp4"), "Invalid recording name.");
        Ok(Part { name, index: 0 })
    }

    pub(crate) fn preview_log(&self, part: Part, path: &Path) -> Result<CombatLog> {
        #[derive(Deserialize)]
        struct Preview {
            sha256: String,
            anchors: Vec<Anchor>,
        }
        ensure!(
            path.extension().is_some_and(|s| s.eq_ignore_ascii_case("txt")),
            "Choose a WoW combat log (.txt)."
        );
        let file = open_file(path)?;
        ensure!(file.metadata()?.len() <= 64 << 20, "Choose a WoW combat log up to 64 MiB.");
        let Preview { sha256, anchors } = self.upload(&format!("log-preview/{}", part.name), &file, &[])?;
        ensure!(!anchors.is_empty(), "No matching events found. Choose another log.");
        Ok(CombatLog { part, file, sha256, anchors })
    }

    pub(crate) fn attach_log(&self, mut log: CombatLog, index: usize, time: f64) -> Result<()> {
        log.file.rewind()?;
        self.upload::<serde::de::IgnoredAny>(
            &format!("log-attach/{}", log.part.name),
            &log.file,
            &[
                ("X-Pepite-Sha256", &log.sha256),
                ("X-Pepite-Index", &index.to_string()),
                ("X-Pepite-Time", &time.to_string()),
                ("X-Pepite-Revision", "none"),
            ],
        )?;
        Ok(())
    }

    pub(crate) fn adjust_log(&self, name: &str, revision: &str, video_t: f64) -> Result<()> {
        ensure!(session_name(name), "Invalid import name");
        self.post::<serde::de::IgnoredAny>(
            "/api/log-adjust",
            serde_json::json!({"name": name, "revision": revision, "video_t": video_t}),
        )?;
        Ok(())
    }

    pub(crate) fn detach_log(&self, name: &str, revision: &str) -> Result<()> {
        ensure!(session_name(name), "Invalid import name");
        self.post::<serde::de::IgnoredAny>(
            "/api/log-detach",
            serde_json::json!({"name": name, "revision": revision}),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_label_encodes_only_the_basename() {
        assert_eq!(video_label(Path::new("/private/Été 100%.MKV")).unwrap(), "%C3%89t%C3%A9%20100%25.MKV");
        assert!(video_label(Path::new("raid.mp4.txt")).is_err());
    }
}
