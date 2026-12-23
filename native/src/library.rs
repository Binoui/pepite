use crate::{
    Clipper, Notice, Tab,
    cut::Marks,
    desk::{Clip, GameTimeline, Part, Project},
    montage::MAX_CUTS,
    player::{self, Command, Frame, Player},
    studio::{Event, Target},
};
use gpui::{prelude::*, *};
use std::{cell::Cell, collections::HashMap, rc::Rc, sync::Arc};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Shelf {
    #[default]
    Saved,
    Recordings,
    Projects,
    Destination,
}

#[derive(Default)]
pub struct Browser {
    pub loaded: bool,
    pub shelf: Shelf,
    pub gallery: bool,
    pub recording_list: bool,
    pub latest: Option<Latest>,
    pub query: String,
    pub searching: bool,
    pub preview: Option<Preview>,
    pub picks: Vec<String>,
    pub extending: bool,
    durations: HashMap<String, f64>,
    measuring: Option<Task<()>>,
    pub list: UniformListScrollHandle,
    pub strip: ScrollHandle,
    pub ruler: Rc<Cell<Bounds<Pixels>>>,
    pub scrubbing: bool,
    pub images: HashMap<Poster, Option<Arc<Image>>>,
}

pub struct Latest {
    part: Part,
    duration: f64,
    pub game: Rc<GameTimeline>,
    _request: Task<()>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Poster {
    Clip(String),
    Recording(Part, usize),
}

pub struct Preview {
    pub file: String,
    pub frame: Option<Frame>,
    pub error: Option<String>,
    player: Player,
    _frames: Task<()>,
}

impl Preview {
    pub fn position(&self) -> f64 {
        self.frame.as_ref().map_or(0., |f| self.player.position(f))
    }

    pub fn length(&self, clip: &Clip) -> f64 {
        self.frame.as_ref().and_then(|f| f.duration).unwrap_or_else(|| clip.duration())
    }
}

impl Browser {
    pub fn order(&self, file: &str) -> Option<usize> {
        self.picks.iter().position(|f| f == file)
    }

    pub fn length(&self, clip: &Clip) -> f64 {
        self.durations.get(&clip.file).copied().unwrap_or_else(|| clip.duration())
    }

    pub fn watching(&self, clip: &Clip) -> bool {
        self.preview.as_ref().is_some_and(|p| p.file == clip.file)
    }

    pub fn pause(&mut self) {
        self.scrubbing = false;
        if let Some(p) = &mut self.preview {
            p.player.send(Command::Pause);
        }
    }

    fn unload(&mut self, cx: &mut App) {
        if let Some(frame) = self.preview.take().and_then(|p| p.frame) {
            cx.drop_image(frame.pixels, None);
        }
    }

    pub fn reorder(&mut self, from: usize, to: usize) {
        if from < self.picks.len() && to < self.picks.len() && from != to {
            let item = self.picks.remove(from);
            self.picks.insert(to, item);
            self.strip.scroll_to_item(to);
        }
    }
}

impl Clipper {
    pub fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.close_warning.is_some() {
            return false;
        }
        if !self.studio.update(cx, |studio, cx| studio.can_close(cx)) {
            self.visit(Tab::Studio, cx);
            return false;
        }
        let current = self.current.as_ref().map(|r| (&r.recording.part, &r.draft));
        let cuts = self.parked.iter().chain(current).any(|(part, draft)| match draft.marks {
            Marks::Empty => false,
            Marks::In(_) => true,
            Marks::Range(cut) => !self.library.clips.iter().any(|clip| {
                clip.covers(part, cut)
                    && (draft.title.trim().is_empty() || clip.title() == draft.title.trim())
            }),
        });
        self.close_warning = match (!self.browser.picks.is_empty(), cuts) {
            (true, true) => Some("Closing discards your montage picks and unexported cuts."),
            (true, false) => Some("Closing discards your montage selection and order."),
            (false, true) => Some("Closing discards your unexported cuts."),
            _ => None,
        };
        if self.close_warning.is_some() {
            self.pause(cx);
            cx.notify();
            return false;
        }
        true
    }

    fn pause(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Library => self.browser.pause(),
            Tab::Clip => {
                self.drag = None;
                self.naming = false;
                if let Some(r) = &mut self.current {
                    r.cancel_probe();
                    r.player.send(Command::Pause);
                }
            }
            Tab::Studio => self.studio.update(cx, |studio, cx| studio.pause(cx)),
        }
    }

    pub fn visit(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.pause(cx);
            self.tab = tab;
            cx.emit(tab);
            self.browser.searching = false;
            if matches!(self.notice, Notice::Saved { .. }) {
                self.notice.clear();
            }
            if tab == Tab::Library {
                self.reconcile(cx);
            }
        }
        cx.notify();
    }

    pub fn navigate(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == Tab::Studio && self.studio.read(cx).busy() {
            return;
        }
        self.visit(tab, cx);
        if tab == Tab::Clip {
            self.resume_clip(cx)
        }
    }

    pub fn shelf(&mut self, shelf: Shelf, cx: &mut Context<Self>) {
        self.browser.pause();
        self.browser.shelf = shelf;
        self.browser.searching = false;
        self.browser.query.clear();
        self.browser.list = Default::default();
        self.visit(Tab::Library, cx);
        self.reconcile(cx);
    }

    pub fn send_picks(&mut self, cx: &mut Context<Self>) {
        let target = if self.browser.extending { Target::Active } else { Target::New };
        self.compose(target, self.browser.picks.clone(), cx);
    }

    pub fn compose(&mut self, target: Target, files: Vec<String>, cx: &mut Context<Self>) {
        if self.studio.read(cx).busy() {
            return;
        }
        self.visit(Tab::Studio, cx);
        self.studio.update(cx, |studio, cx| studio.compose(target, files, &self.library, cx));
    }

    pub fn project(&mut self, project: Project, cx: &mut Context<Self>) {
        if project.format != "montage" {
            cx.open_url(&self.desk.project_url(&project));
            return;
        }
        let files =
            if self.browser.shelf == Shelf::Destination { self.browser.picks.clone() } else { vec![] };
        self.compose(Target::Existing(project), files, cx);
    }

    pub fn studio_event(&mut self, event: &Event, cx: &mut Context<Self>) {
        match event {
            Event::Placed(files) => {
                self.browser.extending = false;
                self.browser.picks.retain(|file| !files.contains(file));
                if self.browser.shelf == Shelf::Destination {
                    self.browser.shelf = Shelf::Saved;
                    self.browser.query.clear();
                }
            }
            Event::Saved(project) => {
                self.refreshing = None;
                self.library.projects.retain(|p| p.id != project.id);
                self.library.projects.insert(0, project.clone());
            }
            Event::Library | Event::AddClips => {
                self.browser.extending = matches!(event, Event::AddClips);
                self.shelf(Shelf::Saved, cx);
                self.refresh(cx);
            }
        }
        cx.notify();
    }

    pub fn open_import(&mut self, part: Part, cx: &mut Context<Self>) {
        self.pending_import = Some(part);
        self.refreshing = None;
        self.refresh(cx);
    }

    pub fn last_seconds(&mut self, i: usize, cx: &mut Context<Self>) {
        let length = self.library.recordings[i].duration;
        if length >= 0.5 {
            self.open(i, Some(Marks::Empty.mark_out(length)), cx);
        }
    }

    pub fn reopen(&mut self, index: usize, cx: &mut Context<Self>) {
        let clip = &self.library.clips[index];
        let part = clip.source();
        if let Some(i) = self.library.recordings.iter().position(|r| r.part == part) {
            let end = clip.end.min(self.library.recordings[i].duration);
            let marks = Marks::between(clip.start, end);
            if marks.cut().is_some() {
                self.mode = clip.mode;
                self.open(i, Some(marks), cx);
                return;
            }
        }
        self.notice =
            Notice::Message("Source recording unavailable. You can still use this clip in Studio.".into());
        cx.notify();
    }

    pub fn filtered_clips(&self) -> Vec<usize> {
        let query = self.browser.query.trim().to_lowercase();
        self.library
            .clips
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                (query.is_empty()
                    || c.title().to_lowercase().contains(&query)
                    || c.file.to_lowercase().contains(&query)
                    || c.game.to_lowercase().contains(&query))
                .then_some(i)
            })
            .collect()
    }

    pub fn reconcile(&mut self, cx: &mut Context<Self>) {
        let clips = &self.library.clips;
        self.browser.picks.retain(|file| clips.iter().any(|clip| &clip.file == file));
        if self.browser.picks.is_empty() && self.browser.shelf == Shelf::Destination {
            self.browser.shelf = Shelf::Saved;
        }
        if self.tab == Tab::Library && self.browser.shelf == Shelf::Recordings && !self.browser.recording_list
        {
            return self.load_latest(cx);
        }
        if self.tab != Tab::Library || self.browser.shelf != Shelf::Saved || self.browser.gallery {
            return;
        }
        let visible = self.filtered_clips();
        if visible.iter().any(|&i| self.browser.watching(&clips[i])) {
            return;
        }
        if let Some(&i) = visible.first() {
            self.watch(i, cx);
        } else {
            self.browser.unload(cx);
        }
    }

    fn load_latest(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.library.recordings.first() else {
            self.browser.latest = None;
            return;
        };
        let part = r.part.clone();
        let duration = r.duration;
        let previous = self.browser.latest.as_ref().filter(|l| l.part == part);
        if previous.is_some_and(|l| l.duration == duration) {
            return;
        }
        let game = previous.map(|l| l.game.clone()).unwrap_or_default();
        self.load_posters([Poster::Recording(part.clone(), r.first)], cx);
        let desk = self.desk.clone();
        let source = part.clone();
        let request = cx.background_spawn(async move { desk.timeline(&source) });
        let task = cx.spawn(async move |this, cx| {
            if let Ok(game) = request.await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(latest) = &mut app.browser.latest {
                        latest.game = Rc::new(game);
                        cx.notify();
                    }
                });
            }
        });
        self.browser.latest = Some(Latest { part, duration, game, _request: task });
    }

    pub fn recent_moment(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(latest) = &self.browser.latest else { return };
        let game = latest.game.clone();
        self.open(0, None, cx);
        if let Some(review) = &mut self.current {
            review.game = game;
            review.moment(index, false);
        }
    }

    pub fn watch(&mut self, index: usize, cx: &mut Context<Self>) {
        self.browser.searching = false;
        self.browser.gallery = false;
        let clip = &self.library.clips[index];
        if let Some(i) = self.filtered_clips().iter().position(|&i| i == index) {
            self.browser.list.scroll_to_item(i, ScrollStrategy::Nearest);
        }
        if self.browser.watching(clip) && self.browser.preview.as_ref().is_some_and(|p| p.error.is_none()) {
            cx.notify();
            return;
        }
        self.browser.unload(cx);
        let (player, updates) = player::open(self.desk.saved_media(clip), 0.);
        let frames = cx.spawn(async move |this, cx| {
            while let Ok(update) = updates.recv().await {
                if this
                    .update(cx, |app, cx| {
                        let Some(preview) = &mut app.browser.preview else { return };
                        match update {
                            Ok(frame) => {
                                if let Some(duration) = frame.duration
                                    && !app.browser.durations.contains_key(&preview.file)
                                {
                                    app.browser.durations.insert(preview.file.clone(), duration);
                                }
                                if let Some(old) = preview.frame.take()
                                    && old.pixels.id != frame.pixels.id
                                {
                                    cx.drop_image(old.pixels, None);
                                }
                                preview.frame = Some(frame);
                            }
                            Err(e) => preview.error = Some(e),
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self.browser.preview =
            Some(Preview { file: clip.file.clone(), frame: None, error: None, player, _frames: frames });
        cx.notify();
    }

    pub fn next_clip(&mut self, delta: isize, cx: &mut Context<Self>) {
        let visible = self.filtered_clips();
        let k = visible.iter().position(|&i| self.browser.watching(&self.library.clips[i])).unwrap_or(0);
        if let Some(&i) = k.checked_add_signed(delta).and_then(|n| visible.get(n)) {
            self.watch(i, cx);
        }
    }

    pub fn play_saved(&mut self, cx: &mut Context<Self>) {
        let Some(preview) = &mut self.browser.preview else { return };
        let Some(i) = self.library.clips.iter().position(|c| c.file == preview.file) else { return };
        if preview.error.is_some() {
            self.watch(i, cx);
            return;
        }
        if preview.frame.as_ref().is_some_and(|f| f.paused)
            && preview.position() >= preview.length(&self.library.clips[i]) - 0.06
        {
            preview.player.send(Command::Seek(0.));
        }
        preview.player.send(Command::Toggle);
    }

    pub fn scrub_saved(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let bounds = self.browser.ruler.get();
        if let Some(preview) = &mut self.browser.preview
            && let Some(clip) = self.library.clips.iter().find(|c| c.file == preview.file)
            && bounds.size.width > px(0.)
        {
            let at = f64::from(((x - bounds.left()) / bounds.size.width).clamp(0., 1.));
            preview.player.send(Command::Seek(at * preview.length(clip)));
            cx.notify();
        }
    }

    pub fn pick(&mut self, file: &str, cx: &mut Context<Self>) {
        self.browser.searching = false;
        if let Some(slot) = self.browser.order(file) {
            self.browser.picks.remove(slot);
        } else if self.browser.picks.len() >= MAX_CUTS {
            self.notice = Notice::Message(format!("A montage can contain up to {MAX_CUTS} clips."));
        } else {
            self.browser.picks.push(file.to_owned());
            self.browser.strip.scroll_to_item(self.browser.picks.len() - 1);
            self.measure_picks(cx);
        }
        cx.notify();
    }

    pub fn measure_picks(&mut self, cx: &mut Context<Self>) {
        let missing: Vec<_> = self
            .browser
            .picks
            .iter()
            .filter(|file| !self.browser.durations.contains_key(*file))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let desk = self.desk.clone();
        self.browser.measuring = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
            if let Ok(lengths) = cx.background_spawn(async move { desk.durations(&missing) }).await {
                let _ = this.update(cx, |app, cx| {
                    app.browser.durations.extend(lengths);
                    cx.notify();
                });
            }
        }));
    }

    pub fn load_posters(&mut self, keys: impl IntoIterator<Item = Poster>, cx: &mut Context<Self>) {
        let mut missing = vec![];
        for key in keys {
            if !self.browser.images.contains_key(&key) {
                self.browser.images.insert(key.clone(), None);
                missing.push(key);
            }
        }
        if missing.is_empty() {
            return;
        }
        let desk = self.desk.clone();
        cx.spawn(async move |this, cx| {
            for key in missing {
                let desk = desk.clone();
                let (key, result) = cx
                    .background_spawn(async move {
                        let bytes = match &key {
                            Poster::Clip(file) => desk.poster(file),
                            Poster::Recording(part, index) => desk.thumbnail(part, *index),
                        };
                        (key, bytes)
                    })
                    .await;
                if this
                    .update(cx, |app, cx| {
                        if let Ok(bytes) = result {
                            app.browser
                                .images
                                .insert(key, Some(Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes))));
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
}
