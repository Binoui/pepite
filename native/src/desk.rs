mod ingest;
use crate::cut::{Cut, Marks};
use crate::montage::{Segment, Timeline};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::time::Duration;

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

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct SyncInfo {
    pub anchor: String,
    pub video_t: f64,
    pub revision: String,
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
    pub fn body(&self) -> serde_json::Value {
        serde_json::json!({
            "game": "wow",
            "action": self.action,
            "zone": self.zone.trim(),
            "opponent": if self.action.allows_opponent() { self.opponent.trim() } else { "" },
            "spell": if self.action.allows_spell() { self.spell.trim() } else { "" },
            "boss": self.boss.trim(),
            "date": self.date.trim(),
            "offset": self.offset,
        })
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

#[derive(Clone, Debug, Deserialize)]
pub struct FindPage {
    pub results: Vec<Play>,
    pub more: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Exact,
    #[default]
    Fast,
}

pub struct Selection {
    pub part: Part,
    pub cut: Cut,
    pub mode: Mode,
}

impl Selection {
    fn body(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.part.name, "part": self.part.index, "mode": self.mode,
            "start": self.cut.start(), "end": self.cut.end()
        })
    }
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
    pub sync: Option<SyncInfo>,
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
    pub inbox: std::path::PathBuf,
    pub exact_cut: bool,
    pub recordings: Vec<Recording>,
    pub clips: Vec<Clip>,
    pub projects: Vec<Project>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct HistoryEntry {
    pub time: String,
    pub action: String,
    pub version: String,
    #[serde(default)]
    pub brief: String,
    #[serde(default)]
    pub title: String,
    pub target: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PreparedPrompt {
    pub id: String,
    pub rev: u64,
    pub version: String,
    pub prompt: String,
    #[serde(default)]
    pub target: String,
    pub thread: Option<String>,
    pub token: String,
}

#[derive(Clone, Deserialize)]
pub struct Project {
    pub id: String,
    pub rev: u64,
    pub title: String,
    pub format: String,
    #[serde(default)]
    pub brief: String,
    pub clips: Vec<String>,
    pub sequence: Option<Vec<Segment>>,
    pub versions: Vec<String>,
    #[serde(default)]
    pub history: Vec<HistoryEntry>,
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

#[derive(Default, Deserialize)]
#[serde(from = "TimelineResponse")]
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

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct ZoneSpan {
    pub a: f64,
    pub b: f64,
    #[serde(default)]
    pub label: String,
}

#[derive(Debug, PartialEq)]
pub struct Activity {
    pub out: f64,
    pub taken: f64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct TimelineResponse {
    moments: Vec<Moment>,
    tags: Vec<f64>,
    lanes: Vec<Lane>,
}

#[derive(Deserialize)]
#[serde(tag = "id", rename_all = "lowercase")]
enum Lane {
    Action {
        #[serde(default)]
        up: Vec<f64>,
        #[serde(default)]
        down: Vec<f64>,
    },
    Where {
        #[serde(default)]
        spans: Vec<ZoneSpan>,
    },
    #[serde(other)]
    Other,
}

impl From<TimelineResponse> for GameTimeline {
    fn from(response: TimelineResponse) -> Self {
        let TimelineResponse { mut moments, tags, lanes } = response;
        moments.extend(tags.into_iter().map(|t| Moment { t, kind: "tag".into(), text: "Your tag".into() }));
        moments.sort_by(|a, b| a.t.total_cmp(&b.t));
        let mut activity = Vec::new();
        let mut zones = Vec::new();
        for lane in lanes {
            match lane {
                Lane::Action { .. } => {
                    if let Some(samples) = lane.activity() {
                        activity = samples;
                    }
                }
                Lane::Where { spans } => {
                    zones = spans.into_iter().filter(|s| !s.label.is_empty() && s.b > s.a).collect();
                }
                Lane::Other => {}
            }
        }
        Self { moments, activity, zones }
    }
}

impl Lane {
    fn activity(self) -> Option<Vec<Activity>> {
        let Self::Action { up, down } = self else { return None };
        if up.iter().chain(&down).all(|&value| value == 0.) {
            return None;
        }
        let samples = (0..up.len().max(down.len())).map(|i| Activity {
            out: up.get(i).copied().unwrap_or_default(),
            taken: down.get(i).copied().unwrap_or_default(),
        });
        Some(samples.collect())
    }
}

#[derive(Deserialize)]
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
    origin: String,
    http: ureq::Agent,
}

impl Desk {
    pub fn new(port: u16) -> Self {
        let http = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        Self { origin: format!("http://127.0.0.1:{port}"), http }
    }

    fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let mut response = self.http.get(format!("{}{path}", self.origin)).call().with_context(|| {
            format!("Cannot reach Pépite at {}. Run `pepite serve` and refresh.", self.origin)
        })?;
        ensure!(response.status().is_success(), "Pépite returned {} for {path}", response.status());
        Ok(response.body_mut().with_config().limit(64 * 1024 * 1024).read_json()?)
    }

    pub fn library(&self) -> Result<Library> {
        #[derive(Deserialize)]
        struct State {
            #[serde(default)]
            inbox: std::path::PathBuf,
            #[serde(default)]
            exact_cut: bool,
            sessions: Vec<Session>,
            clips: Vec<serde_json::Value>,
            #[serde(default)]
            projects: Vec<Project>,
        }
        #[derive(Deserialize)]
        struct Session {
            name: String,
            label: Option<String>,
            #[serde(default)]
            kept: bool,
            #[serde(default)]
            imported: bool,
            sync: Option<SyncInfo>,
            game: Game,
            parts: Vec<Row>,
        }
        #[derive(Deserialize)]
        struct Game {
            #[serde(default)]
            id: String,
            title: String,
        }
        #[derive(Deserialize)]
        struct Row {
            part: usize,
            #[serde(default)]
            first: usize,
            duration: f64,
            live: bool,
            summary: Summary,
        }
        #[derive(Deserialize)]
        struct Summary {
            #[serde(default)]
            places: Vec<Place>,
        }
        #[derive(Deserialize)]
        struct Place {
            name: String,
        }

        let state: State = self.get("/api/state")?;
        let mut recordings = Vec::new();
        for session in state.sessions {
            let name = &session.name;
            ensure!(session_name(name), "Invalid session name");
            let title = session.label.unwrap_or_else(|| {
                format!("{}   {}:{}:{}", &name[..10], &name[11..13], &name[14..16], &name[17..19])
            });
            for row in session.parts.into_iter().rev() {
                if row.duration <= 0. && !row.live {
                    continue;
                }
                recordings.push(Recording {
                    part: Part { name: name.clone(), index: row.part },
                    title: title.clone(),
                    game_id: session.game.id.clone(),
                    game: session.game.title.clone(),
                    place: row.summary.places.into_iter().next().map(|p| p.name),
                    duration: row.duration,
                    live: row.live,
                    imported: session.imported,
                    sync: session.sync.clone(),
                    kept: session.kept,
                    first: row.first,
                });
            }
        }
        let clips = state
            .clips
            .into_iter()
            .filter_map(|clip| serde_json::from_value::<Clip>(clip).ok())
            .filter(|clip| clip_name(&clip.file) && clip.end > clip.start && clip.start >= 0.)
            .collect();
        Ok(Library {
            inbox: state.inbox,
            exact_cut: state.exact_cut,
            recordings,
            clips,
            projects: state.projects,
        })
    }

    pub fn media(&self, part: &Part) -> String {
        if part.name.ends_with(".mp4") {
            format!("{}/s/{}", self.origin, part.name)
        } else {
            format!("{}/s/{}/part{}.m3u8", self.origin, part.name, part.index)
        }
    }

    pub fn timeline(&self, part: &Part) -> Result<GameTimeline> {
        self.get(&format!("/api/timeline?name={}&part={}", part.name, part.index))
    }

    pub fn thumbnail_times(&self, part: &Part) -> Result<Vec<f64>> {
        #[derive(Deserialize)]
        struct Times {
            starts: Vec<f64>,
        }
        let times: Times = self.get(&format!("/api/part?name={}&part={}", part.name, part.index))?;
        Ok(times.starts)
    }

    fn post<T: serde::de::DeserializeOwned>(&self, path: &str, body: impl Serialize) -> Result<T> {
        #[derive(Deserialize)]
        struct Failure {
            error: String,
        }
        let mut response = self
            .http
            .post(format!("{}{path}", self.origin))
            .config()
            .timeout_global(match path {
                "/api/render" | "/api/export" => None,
                "/api/export-preview" => Some(Duration::from_secs(600)),
                _ => Some(Duration::from_secs(60)),
            })
            .build()
            .send_json(body)
            .context("Lost contact with Pépite. Check the Library before retrying.")?;
        if !response.status().is_success() {
            let message = response.body_mut().read_json::<Failure>()?.error;
            if message == "unknown endpoint" {
                bail!("Restart the Pépite service to enable this feature.")
            }
            bail!("{message}");
        }
        Ok(response.body_mut().with_config().limit(64 * 1024 * 1024).read_json()?)
    }

    pub fn poster(&self, file: &str) -> Result<Vec<u8>> {
        ensure!(clip_name(file), "Invalid clip");
        self.jpeg(&format!("/poster/{file}.jpg"))
    }

    pub fn thumbnail(&self, part: &Part, index: usize) -> Result<Vec<u8>> {
        self.jpeg(&format!("/t/{}/{index}.jpg", part.name))
    }

    fn jpeg(&self, path: &str) -> Result<Vec<u8>> {
        let mut res = self.http.get(format!("{}{path}", self.origin)).call()?;
        ensure!(res.status().is_success(), "No poster");
        Ok(res.body_mut().read_to_vec()?)
    }

    pub fn saved_media(&self, clip: &Clip) -> String {
        format!("{}/clip/{}", self.origin, clip.file)
    }

    pub fn keep(&self, selection: &Selection) -> Result<()> {
        self.post::<serde::de::IgnoredAny>("/api/keep", selection.body())?;
        Ok(())
    }

    pub fn unkeep(&self, name: &str) -> Result<()> {
        ensure!(session_name(name), "Invalid session name");
        self.post::<serde::de::IgnoredAny>("/api/unkeep", serde_json::json!({"name": name}))?;
        Ok(())
    }

    pub fn remove_import(&self, name: &str) -> Result<()> {
        ensure!(session_name(name), "Invalid import name");
        self.post::<serde::de::IgnoredAny>("/api/remove-import", serde_json::json!({"name": name}))?;
        Ok(())
    }

    pub fn tag_live(&self) -> Result<usize> {
        #[derive(Deserialize)]
        struct Tagged {
            count: usize,
        }
        let Tagged { count } = self.post("/api/tag", serde_json::json!({}))?;
        Ok(count)
    }

    pub fn split_live(&self) -> Result<usize> {
        #[derive(Deserialize)]
        struct Split {
            part: usize,
        }
        let Split { part } = self.post("/api/split", serde_json::json!({}))?;
        Ok(part)
    }

    pub fn durations(&self, files: &[String]) -> Result<std::collections::HashMap<String, f64>> {
        #[derive(Deserialize)]
        struct Sources {
            durations: std::collections::HashMap<String, f64>,
        }
        ensure!(files.iter().all(|f| clip_name(f)), "Invalid clip name");
        let Sources { durations } = self.post("/api/sources", serde_json::json!({"clips": files}))?;
        Ok(durations)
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
            let url = format!("{}/clip/{}", self.origin, cut.file);
            write!(edl, "%{}%{url},{:.9},{:.9};", url.len(), cut.start, cut.length()).unwrap();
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
        let mut data = serde_json::json!({"title":title,"format":format,"brief":brief,"sequence":cuts});
        if let Some(p) = project {
            data["id"] = p.id.clone().into();
            data["rev"] = p.rev.into();
        }
        self.post("/api/montage", data)
    }

    pub fn prompt(&self, project: &Project) -> Result<PreparedPrompt> {
        self.post("/api/prompt", serde_json::json!({"id":project.id,"rev":project.rev}))
    }

    pub fn handoff(&self, prepared: &PreparedPrompt, action: &str) -> Result<HistoryEntry> {
        self.post(
            "/api/handoff",
            serde_json::json!({
                "id": prepared.id,
                "rev": prepared.rev,
                "version": prepared.version,
                "token": prepared.token,
                "action": action,
            }),
        )
    }

    pub fn render(&self, project: &Project) -> Result<String> {
        #[derive(Deserialize)]
        struct Rendered {
            file: String,
        }
        let result: Rendered =
            self.post("/api/render", serde_json::json!({"id":project.id,"rev":project.rev}))?;
        Ok(result.file)
    }

    pub fn export(&self, selection: &Selection, title: &str) -> Result<Clip> {
        let mut body = selection.body();
        body["label"] = title.into();
        body["note"] = title.into();
        let clip: Clip = self.post("/api/export", body)?;
        ensure!(clip_name(&clip.file), "Invalid exported clip filename");
        ensure!(
            clip.mode == selection.mode,
            "Unexpected export mode. Check the clip before sharing and restart Pépite."
        );
        Ok(clip)
    }

    pub fn export_preview(&self, selection: &Selection) -> Result<(f64, f64)> {
        #[derive(Deserialize)]
        struct Span {
            start: f64,
            end: f64,
        }
        let Span { start, end } = self.post("/api/export-preview", selection.body())?;
        ensure!(start >= 0. && end > start, "Invalid preview range");
        Ok((start, end))
    }

    pub fn show_in_folder(&self, file: &str) -> Result<()> {
        ensure!(clip_name(file), "Invalid clip name");
        self.post::<serde::de::IgnoredAny>("/api/show-in-folder", serde_json::json!({"file": file}))?;
        Ok(())
    }

    pub fn find(&self, query: &FindQuery) -> Result<FindPage> {
        let mut page: FindPage = self.post("/api/find", query.body())?;
        page.results.retain(|play| session_name(&play.name) && play.start >= 0. && play.end >= play.start);
        Ok(page)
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
    fn timeline_keeps_part_seconds_and_orders_tags_with_moments() {
        let game: GameTimeline = serde_json::from_value(serde_json::json!({
            "lanes": [
                {"id": "where", "spans": [{"a": 0, "b": 3, "label": "Warsong Gulch"}]},
                {"id": "action", "up": [0, 12.5], "down": [0, 3, 7]}
            ],
            "moments": [
                {"t": 2, "kind": "kill", "text": "Ash"},
                {"t": 1.5, "kind": "death", "text": "Died"}
            ],
            "tags": [2, 0.5]
        }))
        .unwrap();
        assert_eq!(game.zone_at(1.5), Some("Warsong Gulch"));
        assert_eq!(game.zone_at(4.), None);
        assert_eq!(
            game.activity,
            [
                Activity { out: 0., taken: 0. },
                Activity { out: 12.5, taken: 3. },
                Activity { out: 0., taken: 7. },
            ]
        );
        let moments: Vec<_> = game.moments.iter().map(|m| (m.t, m.kind.as_str(), m.text.as_str())).collect();
        assert_eq!(
            moments,
            [(0.5, "tag", "Your tag"), (1.5, "death", "Died"), (2., "kill", "Ash"), (2., "tag", "Your tag")]
        );
    }

    #[test]
    fn timeline_uses_either_side_of_the_action_lane() {
        for (lane, expected) in [
            (serde_json::json!({"id": "action", "up": [4]}), Activity { out: 4., taken: 0. }),
            (serde_json::json!({"id": "action", "down": [5]}), Activity { out: 0., taken: 5. }),
        ] {
            let game: GameTimeline = serde_json::from_value(serde_json::json!({"lanes": [lane]})).unwrap();
            assert_eq!(game.activity, [expected]);
        }
    }

    #[test]
    fn timeline_has_no_activity_without_nonzero_action_samples() {
        for mut data in [
            serde_json::json!({}),
            serde_json::json!({"lanes": [{"id": "other", "up": [7]}]}),
            serde_json::json!({"lanes": [{"id": "action"}]}),
            serde_json::json!({"lanes": [{"id": "action", "up": [0, 0], "down": [0]}]}),
        ] {
            data["tags"] = serde_json::json!([1]);
            let game: GameTimeline = serde_json::from_value(data).unwrap();
            assert!(game.activity.is_empty());
            assert_eq!(game.moments.len(), 1);
            assert_eq!(game.moments[0].kind, "tag");
        }
    }

    #[test]
    fn legacy_clips_only_block_duplicate_fast_copies() {
        let mut selection = Selection {
            part: Part { name: "2026-11-20_20-00-00".into(), index: 1 },
            cut: Marks::between(1., 5.).cut().unwrap(),
            mode: Mode::Exact,
        };
        let mut data = serde_json::json!({
            "file": "raid.mp4", "session": selection.part.name, "part": 1, "start": 1., "end": 5.
        });
        let legacy: Clip = serde_json::from_value(data.clone()).unwrap();
        data["mode"] = "exact".into();
        let exact: Clip = serde_json::from_value(data).unwrap();
        assert!(exact.matches(&selection));
        assert!(!legacy.matches(&selection));
        selection.cut = Marks::between(1. + 1. / 60., 5.).cut().unwrap();
        assert!(!exact.matches(&selection));
        selection.cut = Marks::between(1., 5.).cut().unwrap();
        selection.mode = Mode::Fast;
        assert!(legacy.matches(&selection));
        assert!(!exact.matches(&selection));
    }

    #[test]
    fn only_session_ids_can_be_used_as_media_paths() {
        let stamp = "2026-11-20_20-00-00";
        let id = "0123456789abcdef0123456789abcdef";
        assert!(session_name(stamp));
        assert!(session_name(&format!("{stamp}.mp4")));
        assert!(session_name(&format!("{stamp}_{id}.mp4")));
        for suffix in [
            "_raid.mp4",
            "_../session.mp4",
            "_bad?.mp4",
            "_0123.mp4",
            "_0123456789abcdef0123456789abcde/.mp4",
        ] {
            assert!(!session_name(&format!("{stamp}{suffix}")));
        }
    }

    #[test]
    fn moment_and_tag_use_different_windows_clamped_to_the_part() {
        let mut event = Moment { t: 35., kind: "kill".into(), text: String::new() };
        assert_eq!(event.marks(60.), Marks::between(15., 39.));
        assert_eq!(event.lead_in(), 29.);
        event.kind = "tag".into();
        assert_eq!(event.marks(60.), Marks::between(5., 37.));
        assert_eq!(event.lead_in(), 15.);
        event.t = 9.;
        assert_eq!(event.marks(10.), Marks::between(0., 10.));
    }

    #[test]
    fn find_query_omits_disallowed_filters_and_trims_text() {
        let mut query = FindQuery {
            action: FindAction::Flag,
            zone: " WSG ".into(),
            opponent: "Severinos".into(),
            spell: " Skull ".into(),
            boss: "  ".into(),
            date: " 2026-12-21 ".into(),
            offset: 25,
        };
        assert_eq!(
            query.body(),
            serde_json::json!({
                "game": "wow",
                "action": "flag",
                "zone": "WSG",
                "opponent": "",
                "spell": "Skull",
                "boss": "",
                "date": "2026-12-21",
                "offset": 25,
            })
        );
        query.action = FindAction::Double;
        assert_eq!(query.body()["opponent"], "Severinos");
        assert_eq!(query.body()["spell"], "");
    }
}
