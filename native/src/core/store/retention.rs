// Library discovery also accepts legacy recordings and standalone MP4s. Only
// directories created by the recorder or Keep range participate in retention.
use super::{numbered, valid_piece_name};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

const MARKER: &str = ".pepite-session";
const FORMAT: &[u8] = b"pepite-hls-v1\n";
pub(super) const KEEP_PREFIX: &str = ".keep-pepite-";

pub(super) fn mark(dir: &Path) -> io::Result<()> {
    fs::File::create_new(dir.join(MARKER))?.write_all(FORMAT)
}

pub(super) fn owned(dir: &Path) -> bool {
    let marker = dir.join(MARKER);
    dir.symlink_metadata().is_ok_and(|m| m.is_dir())
        && marker.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == FORMAT.len() as u64)
        && fs::read(marker).is_ok_and(|data| data == FORMAT)
}

// Fail closed on links, unreadable entries, or files a user added to a
// recording. They must neither trigger rotation nor be swept up by it.
pub(super) fn files(dir: &Path) -> Option<Vec<PathBuf>> {
    if !owned(dir) {
        return None;
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let kind = entry.file_type().ok()?;
        let name = entry.file_name();
        let name = name.to_str()?;
        if kind.is_dir() && name == "thumbs" {
            for thumb in fs::read_dir(entry.path()).ok()? {
                let thumb = thumb.ok()?;
                if !thumb.file_type().ok()?.is_file() || !numbered(thumb.file_name().to_str()?, "", ".jpg") {
                    return None;
                }
                files.push(thumb.path());
            }
        } else if kind.is_file()
            && (matches!(name, MARKER | "game" | "index.m3u8" | "keep" | "tags" | "splits" | "events.jsonl")
                || valid_piece_name(name)
                || numbered(name, ".part", ".m3u8"))
        {
            files.push(entry.path());
        } else {
            return None;
        }
    }
    Some(files)
}

pub(super) fn remove(dir: &Path) -> io::Result<()> {
    let files = files(dir).ok_or_else(|| io::Error::other("Unrecognized recording contents"))?;
    if dir.join("keep").try_exists()? {
        return Err(io::Error::other("Recording is kept"));
    }
    let marker = dir.join(MARKER);
    for file in files {
        if file != marker {
            fs::remove_file(file)?;
        }
    }
    if let Err(e) = fs::remove_dir(dir.join("thumbs"))
        && e.kind() != io::ErrorKind::NotFound
    {
        return Err(e);
    }
    fs::remove_file(marker)?;
    fs::remove_dir(dir)
}

pub(super) fn finalize(dir: &Path) -> io::Result<bool> {
    if !owned(dir) {
        return Ok(false);
    }
    let playlist = dir.join("index.m3u8");
    match playlist.symlink_metadata() {
        Ok(meta) if meta.is_file() => {
            let text = fs::read_to_string(&playlist)?;
            if text.contains("#EXT-X-ENDLIST") {
                return Ok(false);
            }
            // Replace the playlist so a hard link cannot change another file.
            let mut tmp = NamedTempFile::new_in(dir)?;
            let nl = if text.ends_with('\n') || text.is_empty() { "" } else { "\n" };
            writeln!(tmp, "{text}{nl}#EXT-X-ENDLIST")?;
            tmp.persist(playlist)?;
            return Ok(true);
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // A failed recording may have created only its initial metadata.
            if fs::read_dir(dir)?.all(|e| {
                e.is_ok_and(|e| matches!(e.file_name().to_str(), Some(MARKER | "game" | "init.mp4")))
            }) {
                remove(dir)?;
            }
        }
        _ => {}
    }
    Ok(false)
}
