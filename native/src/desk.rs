mod ingest;

use crate::cut::{Cut, Marks};
use crate::montage::{Segment, Timeline};
use anyhow::{Result, ensure};
use pepite_core::core::{
    Desk as CoreDesk, games::wow::finder::Query as CoreQuery, montage::Cut as CoreCut, studio::ProjectData,
};
pub use pepite_core::core::{
    ffmpeg::Mode,
    games::wow::sync::SyncInfo,
    handoff::{HistoryEntry, PreparedPrompt},
    imports::MissingMedia,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Part {
    name: String,
    pub index: usize,
}

impl Part {
    pub fn new(name: String, index: usize) -> Self {
        Self { name, index }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FindAction {
    #[default]
    Any,
    Kill,
    Double,
    Triple,
    Interrupt,
    Death,
    Flag,
    Cast,
}

impl FindAction {
    pub const ALL: [Self; 8] = [
        Self::Any,
        Self::Kill,
        Self::Double,
        Self::Triple,
        Self::Interrupt,
        Self::Death,
        Self::Flag,
        Self::Cast,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Kill => "kill",
            Self::Double => "double",
            Self::Triple => "triple",
            Self::Interrupt => "interrupt",
            Self::Death => "death",
            Self::Flag => "flag",
            Self::Cast => "cast",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Any => "Any play",
            Self::Kill => "Kill",
            Self::Double => "Double kill",
            Self::Triple => "Triple kill",
            Self::Interrupt => "Interrupt",
            Self::Death => "Death",
            Self::Flag => "Flag carry",
            Self::Cast => "Spell / item",
        }
    }

    pub fn allows_opponent(self) -> bool {
        !matches!(self, Self::Death | Self::Flag)
    }

    pub fn allows_spell(self) -> bool {
        !matches!(self, Self::Death | Self::Kill | Self::Double | Self::Triple)
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Flag => "Try an item you used while carrying the flag, like Skull.",
            Self::Interrupt => "Try the spell you stopped, like Holy Light.",
            _ => "Fill in any details you remember from WoW logs and synced imports.",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FindQuery {
    pub action: FindAction,
    pub zone: String,
    pub opponent: String,
    pub spell: String,
    pub boss: String,
    pub date: String,
    pub offset: usize,
}

impl FindQuery {
    fn to_core(&self) -> CoreQuery {
        CoreQuery {
            game: "wow".into(),
            action: self.action.as_str().into(),
            zone: self.zone.trim().to_owned(),
            opponent: if self.action.allows_opponent() {
                self.opponent.trim().to_owned()
            } else {
                String::new()
            },
            spell: if self.action.allows_spell() { self.spell.trim().to_owned() } else { String::new() },
            boss: self.boss.trim().to_owned(),
            date: self.date.trim().to_owned(),
            offset: self.offset,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Play {
    pub name: String,
    pub part: usize,
    pub revision: Option<String>,
    pub t: f64,
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub zone: String,
    #[serde(default)]
    pub boss: String,
    pub reason: String,
}

impl Play {
    pub fn source(&self) -> Part {
        Part::new(self.name.clone(), self.part)
    }
}

#[derive(Clone, Debug)]
pub struct FindPage {
    pub results: Vec<Play>,
    pub more: bool,
}

pub struct Selection {
    pub part: Part,
    pub cut: Cut,
    pub mode: Mode,
}

#[derive(Clone)]
pub struct Recording {
    pub part: Part,
    pub title: String,
    pub game_id: String,
    pub game: String,
    pub place: Option<String>,
    pub duration: f64,
    pub live: bool,
    pub imported: bool,
    pub missing: Option<MissingMedia>,
    pub sync: Option<SyncInfo>,
    pub sync_error: String,
    pub kept: bool,
    pub first: usize,
}

impl Recording {
    pub fn synced(&self) -> bool {
        self.sync.is_some()
    }

    pub fn sync_revision(&self) -> Option<&str> {
        self.sync.as_ref().map(|s| s.revision.as_str())
    }

    pub fn can_keep(&self) -> bool {
        !self.kept && !self.part.name.ends_with(".mp4")
    }

    pub fn label(&self) -> String {
        if self.part.index == 0 {
            self.title.clone()
        } else {
            format!("{} · Part {}", self.title, self.part.index + 1)
        }
    }
}

#[derive(Default)]
pub struct Library {
    pub inbox: PathBuf,
    pub recordings: Vec<Recording>,
    pub clips: Vec<Clip>,
    pub projects: Vec<Project>,
}

#[derive(Clone)]
pub struct Project {
    pub id: String,
    pub rev: u64,
    pub title: String,
    pub format: String,
    pub brief: String,
    pub clips: Vec<String>,
    pub sequence: Option<Vec<Segment>>,
    pub versions: Vec<String>,
    pub history: Vec<HistoryEntry>,
}

impl From<ProjectData> for Project {
    fn from(p: ProjectData) -> Self {
        Self {
            id: p.id,
            rev: p.rev,
            title: p.title,
            format: p.format,
            brief: p.brief,
            clips: p.clips,
            sequence: p.sequence.map(|seq| {
                seq.into_iter().map(|c| Segment { file: c.file, start: c.start, end: c.end }).collect()
            }),
            versions: p.versions,
            history: p.history,
        }
    }
}

#[derive(Clone, Deserialize)]
pub struct Clip {
    pub file: String,
    session: String,
    #[serde(default)]
    part: usize,
    #[serde(default)]
    pub mode: Mode,
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub note: String,
    events: Option<Vec<serde_json::Value>>,
}

impl Clip {
    pub fn source(&self) -> Part {
        Part { name: self.session.clone(), index: self.part }
    }

    pub fn title(&self) -> String {
        if !self.note.trim().is_empty() {
            return self.note.lines().next().unwrap_or_default().trim().to_owned();
        }
        let stem = self.file.trim_end_matches(".mp4");
        let name = stem.split_once('_').filter(|(date, _)| date.len() == 10).map_or(stem, |(_, label)| label);
        let mut label = name.replace(['-', '_'], " ");
        if let Some(first) = label.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        label
    }

    pub fn duration(&self) -> f64 {
        self.end - self.start
    }

    pub fn ticks(&self) -> impl Iterator<Item = f64> + '_ {
        self.events.iter().flatten().filter_map(|event| event.get("t")?.as_f64())
    }

    pub fn matches(&self, selection: &Selection) -> bool {
        self.mode == selection.mode && self.covers(&selection.part, selection.cut)
    }

    pub fn covers(&self, part: &Part, cut: Cut) -> bool {
        self.session == part.name
            && self.part == part.index
            && (self.start - cut.start()).abs() < 0.001
            && (self.end - cut.end()).abs() < 0.001
    }

    pub fn event_count(&self) -> Option<usize> {
        self.events.as_ref().map(Vec::len)
    }
}

#[derive(Default)]
pub struct GameTimeline {
    pub moments: Vec<Moment>,
    pub activity: Vec<Activity>,
    pub zones: Vec<ZoneSpan>,
}

impl GameTimeline {
    pub fn zone_at(&self, t: f64) -> Option<&str> {
        self.zones.iter().find(|z| t >= z.a && t <= z.b).map(|z| z.label.as_str())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ZoneSpan {
    pub a: f64,
    pub b: f64,
    pub label: String,
}

#[derive(Debug, PartialEq)]
pub struct Activity {
    pub out: f64,
    pub taken: f64,
}

pub struct Moment {
    pub t: f64,
    pub kind: String,
    pub text: String,
}

impl Moment {
    pub fn marks(&self, duration: f64) -> Marks {
        let (before, after) = if self.kind == "tag" { (30., 2.) } else { (20., 4.) };
        Marks::between((self.t - before).max(0.), (self.t + after).min(duration))
    }

    pub fn lead_in(&self) -> f64 {
        (self.t - if self.kind == "tag" { 20. } else { 6. }).max(0.)
    }
}

#[derive(Clone)]
pub struct Desk {
    inner: Arc<CoreDesk>,
    sample: Option<Arc<tempfile::TempDir>>,
}

impl Desk {
    pub fn from_env() -> Result<Self> {
        Ok(Self { inner: CoreDesk::from_env()?, sample: None })
    }

    pub fn sample(&self) -> Result<Self> {
        let (cfg, dir) = pepite_core::core::sample::prepare_sample(&self.inner.cfg)?;
        Ok(Self { inner: CoreDesk::new(cfg), sample: Some(Arc::new(dir)) })
    }

    pub fn is_sample(&self) -> bool {
        self.sample.is_some()
    }

    pub fn sample_cut(&self, part: &Part) -> Option<Marks> {
        (self.is_sample() && part.name() == pepite_core::core::sample::SAMPLE_VIDEO)
            .then(|| Marks::between(2., 12.))
    }

    pub fn settings(&self) -> &pepite_core::core::config::Config {
        &self.inner.cfg
    }

    pub fn startup_issues(&self) -> Vec<String> {
        use pepite_core::core::startup::{check_folder, check_media_tools};
        let cfg = self.settings();
        [
            check_media_tools(),
            check_folder(&cfg.inbox, "PEPITE_INBOX"),
            check_folder(&cfg.sessions, "PEPITE_DIR"),
        ]
        .into_iter()
        .filter_map(|result| result.err().map(|e| e.to_string()))
        .collect()
    }

    pub fn library(&self) -> Result<Library> {
        let state = self.inner.state();
        let mut recordings = Vec::new();
        for session in state.sessions {
            let name = &session.name;
            ensure!(session_name(name), "Invalid session name");
            let title = session.label.unwrap_or_else(|| {
                format!("{}   {}:{}:{}", &name[..10], &name[11..13], &name[14..16], &name[17..19])
            });
            for row in session.parts.into_iter().rev() {
                if row.part.duration <= 0. && !row.part.live && session.missing.is_none() {
                    continue;
                }
                recordings.push(Recording {
                    part: Part { name: name.clone(), index: row.part.index },
                    title: title.clone(),
                    game_id: session.game_id.clone(),
                    game: session.game_title.clone(),
                    place: row.summary.places.into_iter().next().map(|p| p.name),
                    duration: row.part.duration,
                    live: row.part.live,
                    imported: session.imported,
                    missing: session.missing,
                    sync: session.sync.clone(),
                    sync_error: session.sync_error.clone(),
                    kept: session.kept,
                    first: row.part.first,
                });
            }
        }
        let clips = state
            .clips
            .into_iter()
            .filter_map(|clip| serde_json::from_value::<Clip>(serde_json::Value::Object(clip)).ok())
            .filter(|clip| clip_name(&clip.file) && clip.end > clip.start && clip.start >= 0.)
            .collect();
        let projects = state.projects.into_iter().map(Project::from).collect();
        Ok(Library { inbox: state.inbox, recordings, clips, projects })
    }

    pub fn media(&self, part: &Part) -> String {
        self.inner
            .media_path(&part.name, part.index)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn timeline(&self, part: &Part) -> Result<GameTimeline> {
        let built = self.inner.timeline(&part.name, part.index)?;
        let mut moments: Vec<Moment> =
            built.moments.into_iter().map(|m| Moment { t: m.t, kind: m.kind, text: m.text }).collect();
        moments.extend(built.tags.into_iter().map(|t| Moment {
            t,
            kind: "tag".into(),
            text: "Your tag".into(),
        }));
        moments.sort_by(|a, b| a.t.total_cmp(&b.t));

        let activity = if built.heat_up.iter().chain(&built.heat_down).all(|&v| v == 0) {
            Vec::new()
        } else {
            (0..built.heat_up.len().max(built.heat_down.len()))
                .map(|i| Activity {
                    out: built.heat_up.get(i).copied().unwrap_or(0) as f64,
                    taken: built.heat_down.get(i).copied().unwrap_or(0) as f64,
                })
                .collect()
        };

        let zones = built.zones.into_iter().map(|z| ZoneSpan { a: z.a, b: z.b, label: z.label }).collect();
        Ok(GameTimeline { moments, activity, zones })
    }

    pub fn thumbnail_times(&self, part: &Part) -> Result<Vec<f64>> {
        self.inner.thumb_times(&part.name, part.index)
    }

    pub fn poster(&self, file: &str) -> Result<Vec<u8>> {
        ensure!(clip_name(file), "Invalid clip");
        self.inner.poster_bytes(file)
    }

    pub fn thumbnail(&self, part: &Part, index: usize) -> Result<Vec<u8>> {
        self.inner.thumbnail_bytes(&part.name, index)
    }

    pub fn saved_media(&self, clip: &Clip) -> String {
        self.inner
            .clip_path(&clip.file)
            .unwrap_or_else(|_| self.inner.inbox.path.join(&clip.file))
            .to_string_lossy()
            .into_owned()
    }

    pub fn keep(&self, selection: &Selection) -> Result<()> {
        self.inner.keep(
            &selection.part.name,
            selection.part.index,
            selection.cut.start(),
            selection.cut.end(),
        )?;
        Ok(())
    }

    pub fn unkeep(&self, name: &str) -> Result<()> {
        ensure!(session_name(name), "Invalid session name");
        self.inner.unkeep(name)?;
        Ok(())
    }

    pub fn remove_import(&self, name: &str) -> Result<()> {
        ensure!(session_name(name), "Invalid import name");
        self.inner.remove_import(name)
    }

    pub fn tag_live(&self) -> Result<usize> {
        let (_, _, _, count) = self.inner.tag()?;
        Ok(count)
    }

    pub fn split_live(&self) -> Result<usize> {
        let (_, part) = self.inner.split()?;
        Ok(part)
    }

    pub fn durations(&self, files: &[String]) -> Result<HashMap<String, f64>> {
        ensure!(files.iter().all(|f| clip_name(f)), "Invalid clip name");
        self.inner.source_durations(files)
    }

    pub fn compose(&self, files: &[String], project: Option<&Project>) -> Result<Timeline> {
        let durations = self.durations(files)?;
        let cuts = project.and_then(|p| p.sequence.clone()).unwrap_or_else(|| {
            files
                .iter()
                .map(|file| Segment {
                    file: file.clone(),
                    start: 0.,
                    end: durations.get(file).copied().unwrap_or_default(),
                })
                .collect()
        });
        ensure!(cuts.iter().all(|cut| files.contains(&cut.file)), "Unknown source in project");
        Timeline::new(cuts, durations)
    }

    pub fn preview(&self, timeline: &Timeline) -> String {
        use std::fmt::Write;
        let mut edl = String::from("edl://");
        for cut in timeline.cuts() {
            let path = self
                .inner
                .clip_path(&cut.file)
                .and_then(|p| std::fs::canonicalize(&p).or(Ok(p)))
                .unwrap_or_else(|_| self.inner.inbox.path.join(&cut.file));
            let s = path.to_string_lossy();
            write!(edl, "%{}%{s},{:.9},{:.9};", s.len(), cut.start, cut.length()).unwrap();
        }
        edl
    }

    pub fn save(
        &self,
        project: Option<&Project>,
        title: &str,
        format: &str,
        brief: &str,
        cuts: &[Segment],
    ) -> Result<Project> {
        let core_cuts: Vec<CoreCut> =
            cuts.iter().map(|c| CoreCut { file: c.file.clone(), start: c.start, end: c.end }).collect();
        let saved = self.inner.save_montage(
            project.map(|p| p.id.as_str()),
            project.map(|p| p.rev),
            title,
            format,
            Some(brief),
            &core_cuts,
        )?;
        Ok(Project::from(saved))
    }

    pub fn prompt(&self, project: &Project) -> Result<PreparedPrompt> {
        self.inner.prepare_prompt(&project.id, project.rev)
    }

    pub fn handoff(&self, prepared: &PreparedPrompt, action: &str) -> Result<HistoryEntry> {
        self.inner.record_handoff(&prepared.id, prepared.rev, &prepared.version, &prepared.token, action)
    }

    pub fn render(&self, project: &Project) -> Result<String> {
        self.inner.render_montage(&project.id, project.rev)
    }

    pub fn export(&self, selection: &Selection, title: &str) -> Result<Clip> {
        let meta = self.inner.export(
            &selection.part.name,
            selection.part.index,
            selection.cut.start(),
            selection.cut.end(),
            title,
            title,
            selection.mode,
        )?;
        let clip: Clip = serde_json::from_value(serde_json::Value::Object(meta))?;
        ensure!(clip_name(&clip.file), "Invalid exported clip filename");
        ensure!(clip.mode == selection.mode, "Unexpected export mode.");
        Ok(clip)
    }

    pub fn export_preview(&self, selection: &Selection) -> Result<(f64, f64)> {
        let (start, end) = self.inner.preview(
            &selection.part.name,
            selection.part.index,
            selection.cut.start(),
            selection.cut.end(),
        )?;
        ensure!(start >= 0. && end > start, "Invalid preview range");
        Ok((start, end))
    }

    pub fn show_in_folder(&self, file: &str) -> Result<()> {
        ensure!(clip_name(file), "Invalid clip name");
        self.inner.show_in_folder(file)
    }

    pub fn find(&self, query: &FindQuery) -> Result<FindPage> {
        let page = self.inner.find(query.to_core())?;
        let results = page
            .results
            .into_iter()
            .filter(|play| session_name(&play.name) && play.start >= 0. && play.end >= play.start)
            .map(|play| Play {
                name: play.name,
                part: play.part,
                revision: play.revision,
                t: play.t,
                start: play.start,
                end: play.end,
                zone: play.zone,
                boss: play.boss,
                reason: play.reason,
            })
            .collect();
        Ok(FindPage { results, more: page.more })
    }
}

fn session_name(name: &str) -> bool {
    let Some((stamp, suffix)) = name.split_at_checked(19) else { return false };
    let valid_stamp = stamp
        .bytes()
        .zip(b"0000-00-00_00-00-00")
        .all(|(byte, expected)| if *expected == b'0' { byte.is_ascii_digit() } else { byte == *expected });
    valid_stamp
        && match suffix {
            "" | ".mp4" => true,
            _ => suffix.strip_prefix('_').and_then(|s| s.strip_suffix(".mp4")).is_some_and(|id| {
                id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            }),
        }
}

fn clip_name(file: &str) -> bool {
    !file.starts_with('.')
        && file.ends_with(".mp4")
        && file.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_at_matches_intervals() {
        let game = GameTimeline {
            moments: vec![],
            activity: vec![
                Activity { out: 0., taken: 0. },
                Activity { out: 12.5, taken: 3. },
                Activity { out: 0., taken: 7. },
            ],
            zones: vec![ZoneSpan { a: 0., b: 3., label: "Warsong Gulch".into() }],
        };
        assert_eq!(game.zone_at(1.5), Some("Warsong Gulch"));
        assert_eq!(game.zone_at(4.), None);
    }

    #[test]
    fn moment_selection_and_lead_in_match_kind() {
        let kill = Moment { t: 50., kind: "kill".into(), text: "Killed Ash".into() };
        assert_eq!(kill.marks(100.).cut().map(|c| (c.start(), c.end())), Some((30., 54.)));
        assert_eq!(kill.lead_in(), 44.);

        let tag = Moment { t: 50., kind: "tag".into(), text: "Your tag".into() };
        assert_eq!(tag.marks(100.).cut().map(|c| (c.start(), c.end())), Some((20., 52.)));
        assert_eq!(tag.lead_in(), 30.);
    }

    #[test]
    fn session_and_clip_name_validation() {
        assert!(session_name("2026-11-20_20-00-00"));
        assert!(session_name("2026-11-20_20-00-00.mp4"));
        assert!(session_name("2026-11-20_20-00-00_0123456789abcdef0123456789abcdef.mp4"));
        assert!(!session_name("../2026-11-20_20-00-00"));
        assert!(clip_name("2026-11-20_win-1.mp4"));
        assert!(!clip_name(".hidden.mp4"));
    }
}
