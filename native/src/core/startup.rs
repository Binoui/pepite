use anyhow::{Result, bail};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub fn find_in_path(program: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(program);
        if is_executable(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let with_exe = dir.join(format!("{program}.exe"));
            if is_executable(&with_exe) {
                return Some(with_exe);
            }
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else { return false };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn check_media_tools() -> Result<()> {
    for tool in ["ffmpeg", "ffprobe"] {
        if find_in_path(tool).is_none() {
            bail!("Cannot find {tool}. Install FFmpeg with ffprobe and add both programs to PATH.");
        }
    }
    Ok(())
}

// Check the nearest existing parent without creating a recorder directory on launch.
pub fn check_folder(path: &Path, setting: &str) -> Result<()> {
    let probe = || -> std::io::Result<()> {
        let path = std::path::absolute(path)?;
        for dir in path.ancestors() {
            match fs::symlink_metadata(dir) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                result => result?,
            };
            fs::read_dir(dir)?;
            tempfile::tempfile_in(dir)?;
            return Ok(());
        }
        Err(std::io::ErrorKind::NotFound.into())
    };
    if let Err(error) = probe() {
        bail!(
            "Cannot write to {} ({error}). Check permissions or set {setting} to a writable folder.",
            path.display()
        );
    }
    Ok(())
}
