use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

pub const MP4_INPUT: &[&str] = &["-protocol_whitelist", "file", "-f", "mov", "-enable_drefs", "0"];
const QUIET: &[&str] = &["-hide_banner", "-loglevel", "error", "-y"];

static DURATIONS: LazyLock<Mutex<HashMap<(String, u64), Option<f64>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Exact,
    #[default]
    Fast,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Fast => "fast",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CopySpan {
    pub start: f64,
    pub end: f64,
    pub first_video: f64,
}

// Relinking may reuse both the managed path and the previous file size.
pub(super) fn remember_duration(path: &Path, duration: f64) {
    if let Ok(meta) = path.metadata()
        && let Ok(mut cache) = DURATIONS.lock()
    {
        cache.insert((path.to_string_lossy().into_owned(), meta.len()), Some(duration));
    }
}

pub fn duration(path: &Path) -> Option<f64> {
    let size = path.metadata().ok()?.len();
    let key = (path.to_string_lossy().into_owned(), size);
    if let Ok(cache) = DURATIONS.lock()
        && let Some(&cached) = cache.get(&key)
    {
        return cached;
    }
    let output = Command::new("ffprobe")
        .args(["-v", "error"])
        .args(MP4_INPUT)
        .args(["-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .ok()?;
    let val = std::str::from_utf8(&output.stdout).ok()?.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    if let Ok(mut cache) = DURATIONS.lock() {
        cache.insert(key, val);
    }
    val
}

pub fn still(source: &[String], out: &Path) -> Result<()> {
    let tmp = out.with_extension("part.jpg");
    let _ = Command::new("ffmpeg")
        .args(QUIET)
        .args(source)
        .args(["-frames:v", "1", "-vf", "scale=320:-2", "-q:v", "5"])
        .arg(&tmp)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !tmp.exists() {
        bail!("Could not create thumbnail {}", out.display());
    }
    std::fs::rename(&tmp, out).context("Could not place thumbnail")?;
    Ok(())
}

fn cut_args(src: &Path, start: f64, length: f64, mode: Mode, origin: f64) -> Vec<String> {
    let seek = if mode == Mode::FAST_MODE { start } else { start.trunc() };
    let mut args: Vec<String> = QUIET.iter().map(|s| (*s).to_owned()).collect();
    args.extend(["-nostdin".into(), "-xerror".into(), "-ss".into(), format!("{:.6}", seek + origin)]);
    args.extend(MP4_INPUT.iter().map(|s| (*s).to_owned()));
    args.extend([
        "-i".into(),
        src.to_string_lossy().into_owned(),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "0:a:0?".into(),
        "-map_metadata".into(),
        "-1".into(),
        "-map_metadata:s".into(),
        "-1".into(),
        "-map_chapters".into(),
        "-1".into(),
    ]);
    if mode == Mode::Fast {
        args.extend(["-t".into(), format!("{length:.6}"), "-c".into(), "copy".into()]);
    } else {
        let offset = start - seek;
        let trim = format!("start={offset:.6}:end={:.6}", offset + length);
        args.extend([
            "-vf".into(),
            format!("settb=AVTB,trim={trim},setpts=PTS-{offset:.6}/TB"),
            "-af".into(),
            format!("atrim={trim},asetpts=PTS-{offset:.6}/TB"),
            "-fps_mode".into(),
            "passthrough".into(),
            "-enc_time_base:v".into(),
            "demux".into(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "veryfast".into(),
            "-crf".into(),
            "18".into(),
            "-c:a".into(),
            "aac".into(),
        ]);
    }
    args
}

impl Mode {
    const FAST_MODE: Self = Self::Fast;
}

fn parse_fraction(s: &str) -> Option<f64> {
    if let Some((num, den)) = s.split_once('/') {
        let n: f64 = num.parse().ok()?;
        let d: f64 = den.parse().ok()?;
        (d != 0.0).then_some(n / d)
    } else {
        s.parse().ok()
    }
}

pub fn copy_span(src: &Path, start: f64, length: f64) -> Result<CopySpan> {
    let error = "Cannot measure Fast copy timestamps. Try Exact cut.";
    let mut args = cut_args(src, start, length, Mode::Fast, 0.0);
    args.extend(["-f".into(), "framecrc".into(), "pipe:1".into()]);
    let mut child = Command::new("ffmpeg")
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context(error)?;

    let stdout = child.stdout.take().context(error)?;
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut first = f64::INFINITY;
    let mut video = f64::INFINITY;
    let mut last = f64::NEG_INFINITY;
    let mut bases: HashMap<i64, f64> = HashMap::new();
    let mut failed = false;

    for line in BufReader::new(stdout).lines() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("{error}");
        }
        let Ok(line) = line else {
            failed = true;
            break;
        };
        if let Some(rest) = line.strip_prefix("#tb ") {
            let mut parts = rest.split_whitespace();
            let stream = parts.next().and_then(|s| s.trim_end_matches(':').parse::<i64>().ok());
            let base = parts.next().and_then(parse_fraction);
            match (stream, base) {
                (Some(s), Some(b)) => {
                    bases.insert(s, b);
                }
                _ => {
                    failed = true;
                    break;
                }
            }
        } else if !line.starts_with('#') && !line.trim().is_empty() {
            let fields: Vec<&str> = line.splitn(5, ',').collect();
            if fields.len() < 4 {
                failed = true;
                break;
            }
            let parsed = (|| -> Option<()> {
                let index: i64 = fields[0].trim().parse().ok()?;
                let pts: i64 = fields[2].trim().parse().ok()?;
                let ticks: i64 = fields[3].trim().parse().ok()?;
                let &base = bases.get(&index)?;
                if ticks <= 0 || pts == i64::MIN {
                    return None;
                }
                let t = pts as f64 * base;
                first = first.min(t);
                last = last.max((pts + ticks) as f64 * base);
                if index == 0 {
                    video = video.min(t);
                }
                Some(())
            })();
            if parsed.is_none() {
                failed = true;
                break;
            }
        }
    }

    if failed {
        let _ = child.kill();
        let _ = child.wait();
        bail!("{error}");
    }
    let status = child.wait().context(error)?;
    if !status.success() || !video.is_finite() {
        bail!("{error}");
    }
    Ok(CopySpan { start: first, end: last, first_video: video })
}

pub fn video_times(clip: &Path) -> Result<(f64, f64)> {
    let output = Command::new("ffprobe")
        .args(["-v", "error"])
        .args(MP4_INPUT)
        .args([
            "-select_streams",
            "v:0",
            "-read_intervals",
            "%+#1",
            "-show_entries",
            "packet=pts_time:format=start_time",
            "-of",
            "csv=p=0",
        ])
        .arg(clip)
        .output()
        .context("Cannot read the first video timestamp.")?;
    if !output.status.success() {
        bail!("Cannot read the first video timestamp.");
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let pts: f64 = lines
        .next()
        .and_then(|s| s.parse().ok())
        .filter(|v: &f64| v.is_finite())
        .context("Cannot read the first video timestamp.")?;
    let start: f64 = lines
        .next()
        .and_then(|s| s.parse().ok())
        .filter(|v: &f64| v.is_finite())
        .context("Cannot read the first video timestamp.")?;
    Ok((pts, start))
}

pub fn cut(src: &Path, start: f64, length: f64, dst: &Path, mode: Mode, origin: f64) -> Result<f64> {
    let mut args = cut_args(src, start, length, mode, origin);
    if mode == Mode::Fast {
        args.extend(["-avoid_negative_ts".into(), "make_zero".into()]);
    }
    args.extend([
        "-abort_on".into(),
        "empty_output_stream".into(),
        "-movflags".into(),
        "+faststart".into(),
        dst.to_string_lossy().into_owned(),
    ]);
    let mut child = Command::new("ffmpeg")
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("ffmpeg failed")?;
    let timeout = Duration::from_secs_f64((10.0 * length).max(120.0));
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("The clip took too long to encode. Try a shorter selection.");
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let mut stderr = String::new();
    if let Some(mut err) = child.stderr.take() {
        let _ = std::io::Read::read_to_string(&mut err, &mut stderr);
    }
    if !status.success() || !dst.exists() || dst.metadata().map_or(0, |m| m.len()) == 0 {
        let msg = stderr.trim();
        bail!("{}", if msg.is_empty() { "ffmpeg failed" } else { msg });
    }
    if mode == Mode::Exact {
        return Ok(0.0);
    }
    let (first, _) = video_times(dst)?;
    Ok(first - copy_span(src, start + origin, length)?.first_video)
}
