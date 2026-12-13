use crate::cut::{Cut, Marks};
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
    pub recordings: Vec<Recording>,
    pub clips: Vec<Clip>,
}

#[derive(Deserialize)]
pub struct Clip {
    pub file: String,
    session: String,
    #[serde(default)]
    part: usize,
    start: f64,
    end: f64,
    events: Option<Vec<serde::de::IgnoredAny>>,
}

impl Clip {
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
            sessions: Vec<Session>,
            clips: Vec<serde_json::Value>,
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
        Ok(Library { recordings, clips })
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

    pub fn export(&self, part: &Part, cut: Cut, label: &str) -> Result<Clip> {
        #[derive(Serialize)]
        struct Export<'a> {
            name: &'a str,
            part: usize,
            start: f64,
            end: f64,
            label: &'a str,
        }
        #[derive(Deserialize)]
        struct Failure {
            error: String,
        }

        let mut response = self
            .http
            .post(format!("{}/api/export", self.origin))
            .send_json(Export {
                name: &part.name,
                part: part.index,
                start: cut.start(),
                end: cut.end(),
                label,
            })
            .context("Export interrupted. Check the inbox before retrying.")?;
        if !response.status().is_success() {
            bail!("{}", response.body_mut().read_json::<Failure>()?.error);
        }
        Ok(response.body_mut().read_json()?)
    }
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
