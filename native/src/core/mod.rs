pub mod clip_format;
pub mod clock;
pub mod config;
pub mod export;
pub mod ffmpeg;
pub mod gameplay;
pub mod games;
pub mod handoff;
pub mod hash;
pub mod imports;
pub mod montage;
pub mod recorder;
pub mod sample;
pub mod startup;
pub mod store;
pub mod studio;
pub mod time_util;

use anyhow::{Result, bail};
use config::Config;
use export::{Inbox, Range};
use ffmpeg::Mode;
use games::{
    PartSummary, PartTimeline, Timelines, game_title,
    wow::{finder::Query, sync::SyncInfo},
};
use handoff::{Handoff, HistoryEntry, PreparedPrompt};
use imports::{Imports, LogPreview, MissingMedia, Session, is_import_name};
use montage::Cut;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use store::{Part, Store};
use studio::{ProjectData, Studio};
use time_util::{now_epoch, round_n};

pub const PAGE_SIZE: usize = 25;

#[derive(Clone, Debug)]
pub struct SessionPartRow {
    pub part: Part,
    pub tags: usize,
    pub summary: PartSummary,
}

#[derive(Clone, Debug)]
pub struct SessionRow {
    pub name: String,
    pub label: Option<String>,
    pub kind: &'static str,
    pub live: bool,
    pub kept: bool,
    pub imported: bool,
    pub missing: Option<MissingMedia>,
    pub sync: Option<SyncInfo>,
    pub sync_error: String,
    pub size: u64,
    pub game_id: String,
    pub game_title: String,
    pub duration: f64,
    pub parts: Vec<SessionPartRow>,
    pub tags: usize,
    pub room: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct FoundPlayRow {
    pub name: String,
    pub part: usize,
    pub revision: Option<String>,
    pub t: f64,
    pub start: f64,
    pub end: f64,
    pub zone: String,
    pub boss: String,
    pub reason: String,
}

#[derive(Clone, Debug)]
pub struct FindPageResult {
    pub results: Vec<FoundPlayRow>,
    pub more: bool,
}

#[derive(Clone, Debug)]
pub struct StateSnapshot {
    pub sessions: Vec<SessionRow>,
    pub clips: Vec<Map<String, Value>>,
    pub projects: Vec<ProjectData>,
    pub inbox: PathBuf,
    pub live: String,
}

struct PreviewSlotGuard<'a>(&'a AtomicUsize);

impl Drop for PreviewSlotGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct Desk {
    pub cfg: Config,
    pub store: Arc<Store>,
    pub inbox: Arc<Inbox>,
    pub imports: Imports,
    pub studio: Arc<Studio>,
    pub handoff: Handoff,
    timelines: HashMap<String, Timelines>,
    empty_timeline: Timelines,
    preview_active: AtomicUsize,
}

impl Desk {
    pub fn from_env() -> Result<Arc<Self>> {
        Ok(Self::new(Config::from_env()?))
    }

    pub fn new(cfg: Config) -> Arc<Self> {
        let store = Store::new(cfg.sessions.clone());
        let inbox = Arc::new(Inbox::new(cfg.inbox.clone()));
        let imports = Imports::new(cfg.inbox.join(".imports"));
        let studio = Studio::new(Arc::clone(&inbox));
        let handoff = Handoff::new(Arc::clone(&studio), Arc::clone(&inbox), cfg.t3_project.clone());
        let mut timelines = HashMap::new();
        timelines.insert("wow".into(), Timelines::for_game("wow", &cfg));
        timelines.insert("cs2".into(), Timelines::for_game("cs2", &cfg));
        Arc::new(Self {
            cfg,
            store,
            inbox,
            imports,
            studio,
            handoff,
            timelines,
            empty_timeline: Timelines::empty(),
            preview_active: AtomicUsize::new(0),
        })
    }

    pub fn session(&self, name: &str) -> Result<Session> {
        if is_import_name(name) {
            Ok(Session::Import(self.imports.get(name)?))
        } else {
            Ok(Session::Store(self.store.get(name)?))
        }
    }

    fn timeline_for(&self, game_id: &str) -> &Timelines {
        self.timelines.get(game_id).unwrap_or(&self.empty_timeline)
    }

    fn build_session_row(&self, s: &Session, size: u64) -> SessionRow {
        let missing = match s {
            Session::Import(imp) => imp.missing,
            Session::Store(_) => None,
        };
        let game_id = s.game();
        let tl = self.timeline_for(&game_id);
        let parts = s.parts();
        let tags = s.tags();
        let mut rows = Vec::with_capacity(parts.len());
        let mut total_dur = 0.0;
        for p in &parts {
            total_dur += p.duration;
            let part_tags = p.tag_times(&tags).count();
            let summary = tl.summary(s, p);
            if p.live && parts.len() > 1 {
                let _ = s.media_path(p);
            }
            rows.push(SessionPartRow { part: p.clone(), tags: part_tags, summary });
        }
        let (label, imported, sync, sync_error, title) = match s {
            Session::Store(_) => (None, false, None, String::new(), game_title(&game_id)),
            Session::Import(imp) => (
                Some(imp.label.clone()),
                true,
                imp.sync_info(),
                imp.sync_error.clone(),
                if imp.pair.is_some() { game_title("wow") } else { "Imported".into() },
            ),
        };
        SessionRow {
            name: s.name().to_owned(),
            label,
            kind: s.kind(),
            live: s.live(),
            kept: s.kept(),
            imported,
            missing,
            sync,
            sync_error,
            size,
            game_id,
            game_title: title,
            duration: total_dur,
            tags: rows.iter().map(|p| p.tags).sum(),
            parts: rows,
            room: None,
        }
    }

    pub fn state(&self) -> StateSnapshot {
        let live = self.store.live_name();
        let raw = self.store.sessions();
        let sizes = self.store.retention_sizes(&raw);
        let kept: std::collections::HashSet<String> =
            raw.iter().filter(|s| s.kept()).map(|s| s.name().to_owned()).collect();
        let room_map = store::room(&sizes, &live, self.cfg.cap, &kept);

        let mut sessions: Vec<SessionRow> = raw
            .into_iter()
            .map(|s| {
                let sz = sizes.get(s.name()).copied().unwrap_or_else(|| s.uncapped_size());
                let mut row = self.build_session_row(&Session::Store(s), sz);
                row.room = room_map.get(&row.name).copied();
                row
            })
            .collect();

        for imp in self.imports.iter_sessions() {
            let sz = imp.size();
            sessions.push(self.build_session_row(&Session::Import(imp), sz));
        }
        sessions.sort_by(|a, b| b.name.cmp(&a.name));

        StateSnapshot {
            sessions,
            clips: self.inbox.clips(),
            projects: self.studio.projects(),
            inbox: self.inbox.path.clone(),
            live,
        }
    }

    pub fn media_path(&self, name: &str, index: usize) -> Result<PathBuf> {
        let s = self.session(name)?;
        let p = s.part(index)?;
        s.media_path(&p)
    }

    pub fn clip_path(&self, file: &str) -> Result<PathBuf> {
        self.inbox.clip(file)
    }

    pub fn timeline(&self, name: &str, index: usize) -> Result<PartTimeline> {
        let s = self.session(name)?;
        let p = s.part(index)?;
        if p.live {
            let _ = s.media_path(&p);
        }
        Ok(self.timeline_for(&s.game()).of_part(&s, &p))
    }

    pub fn thumb_times(&self, name: &str, index: usize) -> Result<Vec<f64>> {
        let s = self.session(name)?;
        let p = s.part(index)?;
        Ok(s.thumb_times(&p))
    }

    pub fn thumbnail_bytes(&self, name: &str, index: usize) -> Result<Vec<u8>> {
        let s = self.session(name)?;
        let path = s.thumb(index)?;
        Ok(fs::read(path)?)
    }

    pub fn poster_bytes(&self, file: &str) -> Result<Vec<u8>> {
        let path = self.inbox.poster(file)?;
        Ok(fs::read(path)?)
    }

    pub fn find(&self, query: Query) -> Result<FindPageResult> {
        let query = query.normalized()?;
        // A paired import can hold an entire combat log. Only open candidates
        // as we reach them, so a full page leaves older snapshots untouched.
        let mut names = self.store.session_names();
        names.extend(self.imports.session_names());
        names.retain(|name| name.starts_with(&query.date));
        names.sort_unstable_by(|a, b| b.cmp(a));

        let mut skipped = 0usize;
        let mut page = Vec::with_capacity(PAGE_SIZE + 1);
        let tl = self.timeline_for(&query.game);

        'outer: for name in names {
            let Ok(session) = self.session(&name) else { continue };
            if session.game() != query.game {
                continue;
            }
            let revision = session.pair().map(|p| p.revision.clone());
            for part in session.parts() {
                if part.duration < 0.5 {
                    continue;
                }
                for play in tl.find(&session, &part, &query) {
                    if skipped < query.offset {
                        skipped += 1;
                        continue;
                    }
                    page.push(FoundPlayRow {
                        name: session.name().to_owned(),
                        part: part.index,
                        revision: revision.clone(),
                        t: play.t,
                        start: play.start,
                        end: play.end,
                        zone: play.zone,
                        boss: play.boss,
                        reason: play.reason,
                    });
                    if page.len() > PAGE_SIZE {
                        break 'outer;
                    }
                }
            }
        }
        let more = page.len() > PAGE_SIZE;
        page.truncate(PAGE_SIZE);
        Ok(FindPageResult { results: page, more })
    }

    pub fn split(&self) -> Result<(String, usize)> {
        let s = self.store.live()?;
        let part = s.split()?;
        Ok((s.name, part.index))
    }

    pub fn tag(&self) -> Result<(String, usize, f64, usize)> {
        let s = self.store.live()?;
        let now = now_epoch();
        s.tag(now)?;
        let t = s.clock(None).of_wall(now);
        let parts = s.parts();
        let chosen = parts
            .iter()
            .filter(|p| p.offset <= t)
            .max_by(|a, b| a.offset.total_cmp(&b.offset))
            .or_else(|| parts.first());
        let (index, offset) = chosen.map_or((0, 0.0), |p| (p.index, p.offset));
        Ok((s.name.clone(), index, round_n(t - offset, 3), s.tags().len()))
    }

    pub fn preview(&self, name: &str, index: usize, start: f64, end: f64) -> Result<(f64, f64)> {
        let s = self.session(name)?;
        let acquired =
            self.preview_active.try_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < 2).then_some(n + 1));
        if acquired.is_err() {
            bail!("Other previews are still running. Try again in a moment.");
        }
        let _guard = PreviewSlotGuard(&self.preview_active);
        let range = export::preview(&s, &s.part(index)?, Range { start, end })?;
        Ok((range.start, range.end))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn export(
        &self,
        name: &str,
        index: usize,
        start: f64,
        end: f64,
        label: &str,
        note: &str,
        mode: Mode,
    ) -> Result<Map<String, Value>> {
        let s = self.session(name)?;
        let part = s.part(index)?;
        let tl = self.timeline_for(&s.game());
        export::export(&self.inbox, tl, &s, &part, Range { start, end }, label, note, mode)
    }

    pub fn keep(&self, name: &str, index: usize, start: f64, end: f64) -> Result<(String, f64)> {
        let s = self.store.get(name)?;
        let p = s.part(index)?;
        let clock = s.clock(Some(&p));
        let kept = self.store.keep(&s, clock.session(start), clock.session(end), Some(&p))?;
        let duration: f64 = kept.parts().iter().map(|x| x.duration).sum();
        Ok((kept.name, duration))
    }

    pub fn unkeep(&self, name: &str) -> Result<bool> {
        let s = self.store.get(name)?;
        s.unkeep()?;
        Ok(s.kept())
    }

    pub fn show_in_folder(&self, file: &str) -> Result<()> {
        self.inbox.show_in_folder(file)
    }

    pub fn import_video(&self, path: &Path) -> Result<String> {
        Ok(self.imports.add_from_path(path)?.name)
    }

    pub fn relink_import(&self, name: &str, path: &Path) -> Result<()> {
        self.imports.relink(name, path)
    }

    pub fn in_recorder_session(&self, path: &Path) -> bool {
        let (Ok(root), Ok(source)) = (self.cfg.sessions.canonicalize(), path.canonicalize()) else {
            return false;
        };
        source
            .strip_prefix(root)
            .ok()
            .and_then(|p| p.iter().next())
            .and_then(|name| name.to_str())
            .is_some_and(store::valid_session_name)
    }

    pub fn preview_log(&self, name: &str, path: &Path) -> Result<LogPreview> {
        self.imports.preview_log(name, path)
    }

    pub fn attach_log(
        &self,
        name: &str,
        raw: &[u8],
        sha256: &str,
        index: usize,
        video_t: f64,
        revision: &str,
    ) -> Result<()> {
        self.imports.attach_log(name, raw, sha256, index, video_t, revision)
    }

    pub fn adjust_log(&self, name: &str, revision: &str, video_t: f64) -> Result<()> {
        self.imports.adjust_log(name, revision, video_t)
    }

    pub fn detach_log(&self, name: &str, revision: &str) -> Result<()> {
        self.imports.detach_log(name, revision)
    }

    pub fn remove_import(&self, name: &str) -> Result<()> {
        self.imports.remove(name)
    }

    pub fn source_durations(&self, clips: &[String]) -> Result<HashMap<String, f64>> {
        let sources = montage::sources(&self.inbox, clips)?;
        Ok(sources.into_iter().map(|(k, v)| (k, v.duration)).collect())
    }

    pub fn save_montage(
        &self,
        id: Option<&str>,
        rev: Option<u64>,
        title: &str,
        format: &str,
        brief: Option<&str>,
        sequence: &[Cut],
    ) -> Result<ProjectData> {
        self.studio.save_montage(id, rev, title, format, brief, sequence)
    }

    pub fn render_montage(&self, id: &str, rev: u64) -> Result<String> {
        self.studio.render_montage(id, rev)
    }

    pub fn prepare_prompt(&self, id: &str, rev: u64) -> Result<PreparedPrompt> {
        self.handoff.prepare(id, rev, None)
    }

    pub fn record_handoff(
        &self,
        id: &str,
        rev: u64,
        version: &str,
        token: &str,
        action: &str,
    ) -> Result<HistoryEntry> {
        self.handoff.record(id, rev, version, token, action)
    }

    pub fn retag(&self, companions: bool) {
        export::retag(&self.inbox, |name| self.session(name), |game| self.timelines.get(game), companions);
    }
}
