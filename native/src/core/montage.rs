use super::export::Inbox;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const FPS: i64 = 30;
pub const SAMPLE_RATE: i64 = 48_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Cut {
    pub file: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub duration: f64,
    pub audio: bool,
}

pub fn validate_sequence(cuts: &[Cut]) -> Result<Vec<Cut>> {
    ensure!(!cuts.is_empty() && cuts.len() <= 50, "Choose between 1 and 50 cuts.");
    let mut out = Vec::with_capacity(cuts.len());
    for cut in cuts {
        ensure!(
            cut.start.is_finite() && cut.end.is_finite() && cut.start >= 0.0 && cut.end >= 0.0,
            "Use finite, nonnegative cut times."
        );
        let diff_ns = (cut.end * 1e9).round() - (cut.start * 1e9).round();
        ensure!(diff_ns >= 1e8, "Each cut must last at least 0.1 seconds.");
        out.push(cut.clone());
    }
    Ok(out)
}

pub fn clip_names(cuts: &[Cut]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for cut in cuts {
        if seen.insert(cut.file.clone()) {
            out.push(cut.file.clone());
        }
    }
    out
}

fn probe(path: &Path) -> Result<Source> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-f",
            "mov",
            "-show_entries",
            "format=duration:stream=codec_type",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .with_context(|| format!("Cannot read video in {name}."))?;
    let info: Value =
        serde_json::from_slice(&output.stdout).with_context(|| format!("Cannot read video in {name}."))?;
    let streams = info
        .get("streams")
        .and_then(Value::as_array)
        .with_context(|| format!("Cannot read video in {name}."))?;
    let types: HashSet<&str> =
        streams.iter().filter_map(|s| s.get("codec_type").and_then(Value::as_str)).collect();
    let duration = info
        .pointer("/format/duration")
        .and_then(|v| v.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| v.as_f64()))
        .unwrap_or(0.0);
    if !output.status.success() || !types.contains("video") || !duration.is_finite() || duration <= 0.0 {
        bail!("Cannot read video in {name}.");
    }
    Ok(Source { path: path.to_path_buf(), duration, audio: types.contains("audio") })
}

pub fn sources(inbox: &Inbox, clips: &[String]) -> Result<HashMap<String, Source>> {
    ensure!(!clips.is_empty() && clips.len() <= 50, "Choose between 1 and 50 clips.");
    let mut paths = Vec::with_capacity(clips.len());
    for name in clips {
        let p = inbox.clip(name).map_err(|_| anyhow::anyhow!("A source clip is missing or invalid."))?;
        paths.push((name.clone(), p));
    }
    let mut out = HashMap::with_capacity(paths.len());
    for (name, path) in paths {
        out.insert(name, probe(&path)?);
    }
    Ok(out)
}

pub fn check_ranges(cuts: &[Cut], media: &HashMap<String, Source>) -> Result<()> {
    for cut in cuts {
        let src = media.get(&cut.file).with_context(|| format!("A source clip is missing or invalid."))?;
        if cut.end > src.duration {
            bail!("Cut exceeds the duration of {}.", cut.file);
        }
    }
    Ok(())
}

pub fn encode(cuts: &[Cut], media: &HashMap<String, Source>, output: &Path) -> Result<()> {
    check_ranges(cuts, media)?;
    let mut inputs: Vec<String> = Vec::new();
    let mut filters: Vec<String> = Vec::new();
    let mut pairs: Vec<String> = Vec::new();
    let mut elapsed = 0.0;
    let mut frames = 0i64;

    for (i, cut) in cuts.iter().enumerate() {
        let source = &media[&cut.file];
        let length = cut.end - cut.start;
        elapsed += length;
        let end_frame = (elapsed * FPS as f64).round() as i64;
        let count = end_frame - frames;
        frames = end_frame;
        let samples = count * SAMPLE_RATE / FPS;
        inputs.extend([
            "-ss".into(),
            format!("{:.6}", cut.start),
            "-t".into(),
            format!("{length:.6}"),
            "-threads".into(),
            "1".into(),
            "-f".into(),
            "mov".into(),
            "-i".into(),
            source.path.to_string_lossy().into_owned(),
        ]);
        filters.push(format!(
            "[{i}:v:0]setpts=PTS-STARTPTS,fps={FPS},tpad=stop_mode=clone:stop={count},trim=end_frame={count},\
             scale=w='2*trunc(min(1920,1080*dar)/2)':h='2*trunc(min(1080,1920/dar)/2)',\
             setsar=1,pad=1920:1080:(ow-iw)/2:(oh-ih)/2,format=yuv420p[v{i}]"
        ));
        let audio = if source.audio {
            format!(
                "[{i}:a:0]aresample={SAMPLE_RATE}:async=1:first_pts=0,aformat=channel_layouts=stereo,apad"
            )
        } else {
            format!("anullsrc=r={SAMPLE_RATE}:cl=stereo")
        };
        filters.push(format!("{audio},atrim=end_sample={samples},asetpts=N/SR/TB[a{i}]"));
        pairs.push(format!("[v{i}][a{i}]"));
    }
    filters.push(format!("{}concat=n={}:v=1:a=1[v][a]", pairs.join(""), cuts.len()));

    let result = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-xerror", "-abort_on", "empty_output_stream"])
        .args(&inputs)
        .args([
            "-filter_complex_threads",
            "2",
            "-filter_complex",
            &filters.join(";"),
            "-map",
            "[v]",
            "-map",
            "[a]",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "18",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-movflags",
            "+faststart",
        ])
        .arg(output)
        .output()
        .context("FFmpeg could not render the montage.")?;
    if !result.status.success() || !output.is_file() || output.metadata().map_or(0, |m| m.len()) == 0 {
        let err = String::from_utf8_lossy(&result.stderr);
        let msg = err.trim();
        bail!("{}", if msg.is_empty() { "FFmpeg could not render the montage." } else { msg });
    }
    Ok(())
}
