use crate::cut::{Cut, Marks};
use crate::montage::{Segment, Timeline};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    name: String,
    pub index: usize,
}

impl Part {
    pub fn title(&self) -> String {
        format!("{}   {}:{}:{}", &self.name[..10], &self.name[11..13], &self.name[14..16], &self.name[17..19])
    }
}

#[derive(Clone)]
pub struct Recording {
    pub part: Part,
    pub game: String,
    pub place: Option<String>,
    pub duration: f64,
    pub live: bool,
}

#[derive(Default)]
pub struct Library {
    pub inbox: std::path::PathBuf,
    pub recordings: Vec<Recording>,
    pub clips: Vec<Clip>,
    pub projects: Vec<Project>,
}

#[derive(Clone, Deserialize)]
pub struct Project {
    pub id: String,
    pub rev: u64,
    pub title: String,
    pub format: String,
    pub clips: Vec<String>,
    pub sequence: Option<Vec<Segment>>,
    pub versions: Vec<String>,
}

#[derive(Clone, Deserialize)]
pub struct Clip {
    pub file: String,
    session: String,
    #[serde(default)]
    part: usize,
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub note: String,
    events: Option<Vec<serde_json::Value>>,
}

impl Clip {
    pub fn ticks(&self) -> impl Iterator<Item = f64> + '_ {
        self.events.iter().flatten().filter_map(|event| event.get("t")?.as_f64())
    }

    pub fn matches(&self, part: &Part, cut: Cut) -> bool {
        self.session == part.name
            && self.part == part.index
            && (self.start - cut.start()).abs() < 0.05
            && (self.end - cut.end()).abs() < 0.05
    }

    pub fn event_count(&self) -> Option<usize> {
        self.events.as_ref().map(Vec::len)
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
            sessions: Vec<Session>,
            clips: Vec<serde_json::Value>,
            #[serde(default)]
            projects: Vec<Project>,
        }
        #[derive(Deserialize)]
        struct Session {
            name: String,
            game: Game,
            parts: Vec<Row>,
        }
        #[derive(Deserialize)]
        struct Game {
            title: String,
        }
        #[derive(Deserialize)]
        struct Row {
            part: usize,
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
            let stamp = name.strip_suffix(".mp4").unwrap_or(name);
            ensure!(
                stamp.len() == 19 && stamp.bytes().all(|c| c.is_ascii_digit() || c == b'-' || c == b'_'),
                "Invalid session name"
            );
            for row in session.parts.into_iter().rev() {
                if row.duration <= 0. && !row.live {
                    continue;
                }
                recordings.push(Recording {
                    part: Part { name: name.clone(), index: row.part },
                    game: session.game.title.clone(),
                    place: row.summary.places.into_iter().next().map(|p| p.name),
                    duration: row.duration,
                    live: row.live,
                });
            }
        }
        let clips = state.clips.into_iter().filter_map(|clip| serde_json::from_value(clip).ok()).collect();
        Ok(Library { inbox: state.inbox, recordings, clips, projects: state.projects })
    }

    pub fn media(&self, part: &Part) -> String {
        if part.name.ends_with(".mp4") {
            format!("{}/s/{}", self.origin, part.name)
        } else {
            format!("{}/s/{}/part{}.m3u8", self.origin, part.name, part.index)
        }
    }

    pub fn timeline(&self, part: &Part) -> Result<Vec<Moment>> {
        #[derive(Deserialize)]
        struct Timeline {
            moments: Vec<Moment>,
            tags: Vec<f64>,
        }
        let Timeline { mut moments, tags } =
            self.get(&format!("/api/timeline?name={}&part={}", part.name, part.index))?;
        moments.extend(tags.into_iter().map(|t| Moment { t, kind: "tag".into(), text: "Your tag".into() }));
        moments.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(moments)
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
            .timeout_global(if path == "/api/render" { None } else { Some(Duration::from_secs(60)) })
            .build()
            .send_json(body)
            .context("Lost contact with Pépite. Check the Library before retrying.")?;
        if !response.status().is_success() {
            let message = response.body_mut().read_json::<Failure>()?.error;
            if message == "unknown endpoint" {
                bail!("Restart the Pépite service to enable Studio.")
            }
            bail!("{message}");
        }
        Ok(response.body_mut().with_config().limit(64 * 1024 * 1024).read_json()?)
    }

    pub fn poster(&self, file: &str) -> Result<Vec<u8>> {
        ensure!(clip_name(file), "Invalid clip");
        let mut res = self.http.get(format!("{}/poster/{file}.jpg", self.origin)).call()?;
        ensure!(res.status().is_success(), "No poster");
        Ok(res.body_mut().read_to_vec()?)
    }

    pub fn compose(&self, files: &[String], project: Option<&Project>) -> Result<Timeline> {
        #[derive(Deserialize)]
        struct Sources {
            durations: std::collections::HashMap<String, f64>,
        }
        ensure!(files.iter().all(|f| clip_name(f)), "Invalid clip name");
        let Sources { durations } = self.post("/api/sources", serde_json::json!({"clips": files}))?;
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

    pub fn save(&self, project: Option<&Project>, title: &str, cuts: &[Segment]) -> Result<Project> {
        let mut data = serde_json::json!({"title":title,"sequence":cuts});
        if let Some(p) = project {
            data["id"] = p.id.clone().into();
            data["rev"] = p.rev.into();
        }
        self.post("/api/montage", data)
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

    pub fn export(&self, part: &Part, cut: Cut, label: &str) -> Result<Clip> {
        self.post(
            "/api/export",
            serde_json::json!({
                "name":part.name,"part":part.index,"start":cut.start(),"end":cut.end(),"label":label
            }),
        )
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
}
