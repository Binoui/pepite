mod desk;
mod ingest;
mod library;
mod player;
mod studio;
mod ui;

use pepite_core::{cut, montage};

use std::{cell::Cell, collections::HashMap, rc::Rc, time::Duration};

use cut::{Drag, Marks, View};
use desk::{Desk, GameTimeline, Library, Mode, Part, Recording, Selection};
use gpui::{prelude::*, *};
use library::{Browser, Shelf};
use player::{Command, Frame, Player};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Library,
    Clip,
    Studio,
}

impl Tab {
    fn title(self, sample: bool) -> String {
        let app = if sample { "Pépite · Sample" } else { "Pépite" };
        let tab = match self {
            Self::Library => "Library",
            Self::Clip => "Clip",
            Self::Studio => "Studio",
        };
        format!("{app} · {tab}")
    }
}

impl EventEmitter<Tab> for Clipper {}

#[derive(Default)]
struct Draft {
    position: f64,
    marks: Marks,
    previous: Vec<Marks>,
    zoom: Option<View>,
    title: String,
}

impl Draft {
    fn mark(&mut self, marks: Marks) {
        if self.marks != marks {
            self.previous.push(self.marks);
            self.marks = marks;
        }
    }
}

struct Clipper {
    tab: Tab,
    studio: Entity<studio::Studio>,
    browser: Browser,
    ingest: ingest::Ingest,
    parked: HashMap<Part, Draft>,
    pending_import: Option<Part>,
    close_warning: Option<&'static str>,
    naming: bool,
    keeping: Option<Task<()>>,
    focus: FocusHandle,
    desk: Desk,
    library: Library,
    current: Option<Review>,
    refreshing: Option<Task<()>>,
    mode: Mode,
    notice: Notice,
    startup_issues: Vec<String>,
    error: Option<String>,
    track: Rc<Cell<Bounds<Pixels>>>,
    overview: ui::Overview,
    drag: Option<Gesture>,
}

#[derive(Clone, Copy)]
enum Gesture {
    Edit(Drag),
    Pan { origin: View, down_x: Pixels },
    Game { origin: View, down: Point<Pixels>, panning: bool },
}

enum Notice {
    Idle,
    Saving,
    Message(String),
    Saved { file: String, message: String, showing: Option<Task<()>> },
}

impl Notice {
    fn saving(&self) -> bool {
        matches!(self, Self::Saving)
    }

    fn clear(&mut self) {
        if !self.saving() {
            *self = Self::Idle;
        }
    }
}

struct Review {
    recording: Recording,
    player: Player,
    frame: Option<Frame>,
    error: Option<String>,
    game: Rc<GameTimeline>,
    thumbnails: Vec<f64>,
    moments_error: Option<String>,
    filter: Option<String>,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    draft: Draft,
    _frames: Task<()>,
    timeline: Option<Task<()>>,
    probe: Option<Task<()>>,
    preview_error: Option<String>,
}

impl Review {
    fn selection(&self, mode: Mode) -> Option<Selection> {
        Some(Selection { part: self.recording.part.clone(), cut: self.draft.marks.cut()?, mode })
    }

    fn cancel_probe(&mut self) {
        self.probe = None;
        self.preview_error = None;
    }

    fn view(&self) -> View {
        self.draft.zoom.unwrap_or(View { start: 0., length: self.recording.duration })
    }

    fn set_view(&mut self, view: View) {
        self.draft.zoom = (view.length < self.recording.duration).then_some(view);
    }

    fn reveal(&mut self, time: f64) {
        if let Some(view) = self.draft.zoom
            && !view.contains(time)
        {
            self.set_view(View::around(time, view.length, self.recording.duration));
        }
    }

    fn position(&self) -> f64 {
        self.frame
            .as_ref()
            .map_or(self.draft.position, |f| self.player.position(f))
            .clamp(0., self.recording.duration)
    }

    fn seek(&mut self, time: f64) {
        let time = time.clamp(0., self.recording.duration);
        self.selected = None;
        self.reveal(time);
        self.player.send(Command::Seek(time));
    }

    fn preview(&mut self, start: f64, end: f64) {
        self.reveal(start);
        self.player.send(Command::Preview { start, end });
    }

    fn neighbor(&self, back: bool) -> Option<usize> {
        let at = self.position();
        let mut visible = self.visible_moments();
        if back {
            visible.rfind(|&i| self.selected.map_or(self.game.moments[i].t < at, |n| i < n))
        } else {
            visible.find(|&i| self.selected.map_or(self.game.moments[i].t > at, |n| i > n))
        }
    }

    fn visible_moments(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        (0..self.game.moments.len())
            .filter(|&i| self.filter.as_deref().is_none_or(|kind| self.game.moments[i].kind == kind))
    }

    fn moment(&mut self, index: usize, clip: bool) {
        let event = &self.game.moments[index];
        let duration = self.recording.duration;
        if clip {
            let marks = event.marks(duration);
            self.draft.mark(marks);
            let start = marks.start().unwrap_or_default();
            if duration > 120. || self.draft.zoom.is_some() {
                let middle = marks.cut().map_or(start, |c| start + c.length() / 2.);
                self.set_view(View::around(middle, 60., duration));
            }
            self.seek(start);
        } else {
            let time = event.lead_in().min(duration);
            if self.draft.marks.cut().is_none() {
                if self.draft.zoom.is_none() && duration > 120. {
                    self.set_view(View::around(time, 60., duration));
                }
                self.reveal(time);
            }
            self.player.send(Command::Seek(time));
            self.player.send(Command::Toggle);
        }
        self.selected = Some(index);
        if self.filter.as_deref().is_some_and(|kind| self.game.moments[index].kind != kind) {
            self.filter = None;
        }
        let row = self.visible_moments().take_while(|&i| i < index).count();
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
    }
}

impl Clipper {
    fn new(desk: Desk, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let studio = cx.new(|_| studio::Studio::new(desk.clone()));
        cx.subscribe(&studio, |app, _, event, cx| app.studio_event(event, cx)).detach();
        let mut app = Self {
            tab: Tab::Library,
            browser: Browser::default(),
            ingest: Default::default(),
            studio,
            parked: HashMap::new(),
            pending_import: None,
            close_warning: None,
            naming: false,
            keeping: None,
            focus,
            desk,
            library: Library::default(),
            current: None,
            refreshing: None,
            mode: Mode::Exact,
            notice: Notice::Idle,
            startup_issues: Vec::new(),
            error: None,
            track: Default::default(),
            overview: Default::default(),
            drag: None,
        };
        cx.observe_window_activation(window, |app, window, _| {
            if !window.is_window_active() {
                app.drag = None;
            }
        })
        .detach();
        let owner = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            owner.update(cx, |app, cx| app.can_close(cx)).unwrap_or(true)
        });
        app.refresh(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(6)).await;
                if this
                    .update(cx, |app, cx| {
                        if app.tab != Tab::Studio
                            && (app.current.as_ref().is_some_and(|r| r.recording.live)
                                || app.tab == Tab::Library && app.error.is_none())
                        {
                            app.refresh(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        app
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing.is_some() || self.notice.saving() {
            return;
        }
        let desk = self.desk.clone();
        let check_setup = !self.browser.loaded || !self.startup_issues.is_empty();
        let list =
            cx.background_spawn(async move { (desk.library(), check_setup.then(|| desk.startup_issues())) });
        self.refreshing = Some(cx.spawn(async move |this, cx| {
            let (result, issues) = list.await;
            let _ = this.update(cx, |app, cx| {
                app.refreshing = None;
                if let Some(issues) = issues {
                    app.startup_issues = issues;
                }
                match result {
                    Err(e) => app.error = Some(e.to_string()),
                    Ok(library) => app.set_library(library, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn set_library(&mut self, library: Library, cx: &mut Context<Self>) {
        let first = !self.browser.loaded;
        self.library = library;
        self.error = None;
        self.browser.loaded = true;
        // A shortcut can open Finder while the initial library scan is running.
        if first
            && self.browser.shelf == Shelf::Saved
            && self.library.clips.is_empty()
            && !self.library.recordings.is_empty()
        {
            self.browser.shelf = Shelf::Recordings;
        }
        let recordings = &self.library.recordings;
        if let Some(review) = &mut self.current {
            if let Some(row) =
                recordings.iter().find(|row| row.part == review.recording.part && row.missing.is_none())
            {
                let live = review.recording.live;
                let sync_changed = review.recording.sync_revision() != row.sync_revision();
                if sync_changed {
                    // A pending timeline belongs to the old pairing, including after Detach.
                    review.timeline = None;
                    review.game = Default::default();
                    review.selected = None;
                    review.filter = None;
                    review.moments_error = None;
                }
                review.recording = row.clone();
                if live || sync_changed || self.tab == Tab::Clip {
                    self.load_timeline(cx);
                }
            } else {
                self.park(cx);
            }
        }
        if first
            && self.desk.is_sample()
            && let Some((index, marks)) = self
                .library
                .recordings
                .iter()
                .enumerate()
                .find_map(|(i, r)| self.desk.sample_cut(&r.part).map(|marks| (i, marks)))
        {
            self.open(index, Some(marks), cx);
            self.notice = Notice::Message(
                "Sample cut   ·   Press P to preview and Ctrl+Enter to export to the sample folder.".into(),
            );
        } else if let Some(part) = self.pending_import.take() {
            if let Some(i) = self.library.recordings.iter().position(|row| row.part == part) {
                self.open(i, None, cx);
            } else {
                self.notice = Notice::Message("Imported recording unavailable. Refresh Library.".into());
            }
        } else if self.tab == Tab::Clip && self.current.is_none() {
            self.resume_clip(cx);
        }
        self.reconcile(cx);
    }

    fn park(&mut self, cx: &mut Context<Self>) {
        self.drag = None;
        self.overview = Default::default();
        if let Some(mut old) = self.current.take() {
            old.draft.position = old.position();
            self.parked.insert(old.recording.part, old.draft);
            if let Some(frame) = old.frame {
                cx.drop_image(frame.pixels, None);
            }
        }
    }

    fn resume_clip(&mut self, cx: &mut Context<Self>) {
        if self.current.is_none()
            && let Some(i) = self.library.recordings.iter().position(|r| r.duration > 0.)
        {
            self.open(i, None, cx);
        }
    }

    fn open(&mut self, index: usize, cut: Option<Marks>, cx: &mut Context<Self>) {
        self.open_with_view(index, cut, None, cx);
    }

    fn open_with_view(
        &mut self,
        index: usize,
        cut: Option<Marks>,
        zoom: Option<View>,
        cx: &mut Context<Self>,
    ) {
        let recording = self.library.recordings[index].clone();
        if recording.missing.is_some() {
            self.relink_recording(recording.part, cx);
            return;
        }
        if recording.duration <= 0. {
            return;
        }
        self.visit(Tab::Clip, cx);
        self.notice.clear();
        if let Some(review) = &mut self.current
            && review.recording.part == recording.part
            && review.error.is_none()
        {
            if let Some(marks) = cut {
                review.draft.mark(marks);
                if let Some(view) = zoom {
                    review.set_view(view);
                }
                review.seek(marks.start().unwrap_or_default());
            }
            return;
        }
        self.park(cx);
        let mut draft = self.parked.remove(&recording.part).unwrap_or_default();
        if let Some(marks) = cut {
            draft.mark(marks);
            draft.position = marks.start().unwrap_or_default();
            draft.zoom = zoom.filter(|v| v.length < recording.duration);
        }
        let (player, updates) = player::open(self.desk.media(&recording.part), draft.position);
        let frames = cx.spawn(async move |this, cx| {
            while let Ok(update) = updates.recv().await {
                if this
                    .update(cx, |app, cx| {
                        let Some(review) = &mut app.current else { return };
                        match update {
                            Ok(frame) => {
                                if !frame.paused
                                    && matches!(app.drag, None | Some(Gesture::Game { .. }))
                                    && review.frame.is_some()
                                    && (review.selected.is_none() || review.draft.marks.cut().is_none())
                                    && review.draft.zoom.is_some_and(|view| view.contains(review.position()))
                                {
                                    review.reveal(review.player.position(&frame));
                                }
                                if let Some(old) = review.frame.take()
                                    && old.pixels.id != frame.pixels.id
                                {
                                    cx.drop_image(old.pixels, None);
                                }
                                review.frame = Some(frame);
                            }
                            Err(e) => review.error = Some(e),
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self.current = Some(Review {
            recording,
            player,
            frame: None,
            error: None,
            game: Rc::default(),
            thumbnails: Vec::new(),
            moments_error: None,
            filter: None,
            selected: None,
            scroll: UniformListScrollHandle::new(),
            draft,
            _frames: frames,
            timeline: None,
            probe: None,
            preview_error: None,
        });
        self.load_timeline(cx);
        cx.notify();
    }

    fn load_timeline(&mut self, cx: &mut Context<Self>) {
        let Some(review) = &mut self.current else { return };
        if review.timeline.is_some() {
            return;
        }
        let desk = self.desk.clone();
        let part = review.recording.part.clone();
        let request = cx.background_spawn(async move { (desk.timeline(&part), desk.thumbnail_times(&part)) });
        review.timeline = Some(cx.spawn(async move |this, cx| {
            let (result, times) = request.await;
            let _ = this.update(cx, |app, cx| {
                let Some(review) = &mut app.current else { return };
                review.timeline = None;
                if let Ok(times) = times {
                    review.thumbnails = times;
                }
                match result {
                    Ok(game) => {
                        review.selected = review.selected.and_then(|i| {
                            let old = &review.game.moments[i];
                            let same =
                                |e: &desk::Moment| e.t == old.t && e.kind == old.kind && e.text == old.text;
                            if game.moments.get(i).is_some_and(same) {
                                Some(i)
                            } else {
                                game.moments.iter().position(same)
                            }
                        });
                        review.game = Rc::new(game);
                        review.moments_error = None;
                    }
                    Err(e) => review.moments_error = Some(e.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn preview(&mut self, cx: &mut Context<Self>) {
        let Some(review) = &mut self.current else { return };
        let Some(selection) = review.selection(self.mode) else { return };
        if review.probe.is_some() || review.error.is_some() || review.frame.is_none() {
            return;
        }
        self.notice.clear();
        review.preview_error = None;
        if self.mode == Mode::Exact {
            let cut = selection.cut;
            review.preview(cut.start(), cut.end());
        } else {
            review.player.send(Command::Pause);
            let desk = self.desk.clone();
            let probe = cx.background_spawn(async move { desk.export_preview(&selection) });
            review.probe = Some(cx.spawn(async move |this, cx| {
                let result = probe.await;
                let _ = this.update(cx, |app, cx| {
                    let Some(review) = &mut app.current else { return };
                    review.probe = None;
                    match result {
                        Ok((start, end)) => review.preview(start, end),
                        Err(e) => {
                            review.preview_error = Some(format!("Fast preview failed. {e} Try Exact cut."))
                        }
                    }
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    fn show_in_folder(&mut self, cx: &mut Context<Self>) {
        let Notice::Saved { file, showing, .. } = &mut self.notice else { return };
        if showing.is_some() {
            return;
        }
        let desk = self.desk.clone();
        let file = file.clone();
        let request = cx.background_spawn(async move { desk.show_in_folder(&file) });
        *showing = Some(cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |app, cx| {
                let Notice::Saved { file, message, showing } = &mut app.notice else { return };
                *showing = None;
                *message = match result {
                    Ok(()) => format!("Selected {file} in folder"),
                    Err(e) => format!("Cannot show clip in folder. {e}"),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let Some(review) = &mut self.current else { return };
        let Some(selection) = review.selection(self.mode) else { return };
        if self.notice.saving() || review.error.is_some() || review.frame.is_none() {
            return;
        }
        review.cancel_probe();
        let title = review.draft.title.trim().to_owned();
        self.naming = false;
        if let Some(saved) = self
            .library
            .clips
            .iter()
            .find(|clip| clip.matches(&selection) && (title.is_empty() || clip.title() == title))
        {
            let text = format!("Already saved as {}", saved.file);
            self.notice = Notice::Saved { file: saved.file.clone(), message: text, showing: None };
            cx.notify();
            return;
        }
        self.refreshing = None;
        review.player.send(Command::Pause);
        self.notice = Notice::Saving;
        let desk = self.desk.clone();
        let save = cx.background_spawn(async move { desk.export(&selection, &title) });
        cx.spawn(async move |this, cx| {
            let result = save.await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(clip) => {
                        let message = format!(
                            "Saved {}{}",
                            clip.file,
                            if clip.event_count().is_none() { " (game events unavailable)" } else { "" }
                        );
                        app.notice = Notice::Saved { file: clip.file.clone(), message, showing: None };
                        if app.library.clips.is_empty()
                            && app.browser.shelf == Shelf::Recordings
                            && app.tab == Tab::Clip
                        {
                            app.browser.shelf = Shelf::Saved;
                            app.browser.query.clear();
                        }
                        app.library.clips.insert(0, clip);
                        app.reconcile(cx);
                        if app.pending_import.is_some() {
                            app.refresh(cx);
                        }
                    }
                    Err(e) => {
                        app.notice = Notice::Message(format!("Export failed. {e}"));
                        app.refresh(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        let Some(review) = &self.current else { return };
        if !review.recording.can_keep() || self.keeping.is_some() || self.notice.saving() {
            return;
        }
        let Some(selection) = review.selection(self.mode) else { return };
        let desk = self.desk.clone();
        let result = cx.background_spawn(async move { desk.keep(&selection) });
        self.keeping = Some(cx.spawn(async move |this, cx| {
            let kept = result.await;
            let _ = this.update(cx, |app, cx| {
                app.keeping = None;
                if !app.notice.saving() {
                    app.notice = Notice::Message(match kept {
                        Ok(()) => "Range protected in Recordings".into(),
                        Err(error) => format!("Could not keep this range. {error}"),
                    });
                }
                app.refresh(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn unkeep(&mut self, name: String, cx: &mut Context<Self>) {
        if self.keeping.is_some() || self.notice.saving() {
            return;
        }
        let desk = self.desk.clone();
        let result = cx.background_spawn(async move { desk.unkeep(&name) });
        self.keeping = Some(cx.spawn(async move |this, cx| {
            let outcome = result.await;
            let _ = this.update(cx, |app, cx| {
                app.keeping = None;
                if !app.notice.saving() {
                    app.notice = Notice::Message(match outcome {
                        Ok(()) => "Recording returned to automatic rotation".into(),
                        Err(error) => format!("Could not unkeep recording. {error}"),
                    });
                }
                app.refresh(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn remove_import(&mut self, name: String, cx: &mut Context<Self>) {
        if self.keeping.is_some() || self.notice.saving() || self.ingest.busy() {
            return;
        }
        if self.current.as_ref().is_some_and(|r| r.recording.part.name() == name) {
            self.park(cx);
        }
        self.parked.retain(|part, _| part.name() != name);
        let desk = self.desk.clone();
        let result = cx.background_spawn(async move { desk.remove_import(&name) });
        self.keeping = Some(cx.spawn(async move |this, cx| {
            let outcome = result.await;
            let _ = this.update(cx, |app, cx| {
                app.keeping = None;
                if !app.notice.saving() {
                    app.notice = Notice::Message(match outcome {
                        Ok(()) => "Imported recording removed".into(),
                        Err(error) => format!("Could not remove import. {error}"),
                    });
                }
                app.refresh(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn tag_live(&mut self, cx: &mut Context<Self>) {
        let desk = self.desk.clone();
        let request = cx.background_spawn(async move { desk.tag_live() });
        cx.spawn(async move |this, cx| {
            let outcome = request.await;
            let _ = this.update(cx, |app, cx| {
                if !app.notice.saving() {
                    app.notice = Notice::Message(match outcome {
                        Ok(count) => format!("Tagged live moment ({count} this session)"),
                        Err(error) => format!("Could not tag moment. {error}"),
                    });
                }
                app.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn split_live(&mut self, cx: &mut Context<Self>) {
        let desk = self.desk.clone();
        let request = cx.background_spawn(async move { desk.split_live() });
        cx.spawn(async move |this, cx| {
            let outcome = request.await;
            let _ = this.update(cx, |app, cx| {
                if !app.notice.saving() {
                    app.notice = Notice::Message(match outcome {
                        Ok(part) => format!("Part {} started", part + 1),
                        Err(error) => format!("Could not split recording. {error}"),
                    });
                }
                app.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Keep => return self.keep(cx),
            Action::Unkeep => {
                if let Some(name) = self
                    .current
                    .as_ref()
                    .filter(|r| r.recording.kept)
                    .map(|r| r.recording.part.name().to_owned())
                {
                    self.unkeep(name, cx);
                }
                return;
            }
            Action::TagLive => return self.tag_live(cx),
            Action::SplitLive => return self.split_live(cx),
            Action::Refresh => return self.refresh(cx),
            Action::Export => return self.export(cx),
            Action::Preview => return self.preview(cx),
            Action::ShowInFolder => return self.show_in_folder(cx),
            _ => {}
        }
        let Some(r) = &mut self.current else { return };
        if r.frame.is_none() || r.error.is_some() {
            return;
        }
        let at = r.position();
        let duration = r.recording.duration;
        r.cancel_probe();
        match action {
            Action::Toggle => r.player.send(Command::Toggle),
            Action::Step(delta) => r.seek(at + delta),
            Action::Seek(t) => r.seek(t),
            Action::MarkIn => r.draft.mark(r.draft.marks.mark_in(at, duration)),
            Action::MarkOut => r.draft.mark(r.draft.marks.mark_out(at)),
            Action::Last30 => r.draft.mark(Marks::Empty.mark_out(at)),
            Action::Zoom => {
                if r.draft.zoom.is_some() {
                    r.draft.zoom = None;
                } else {
                    r.set_view(View::around(at, 60., duration));
                }
            }
            Action::Clear => {
                r.selected = None;
                r.draft.mark(Marks::Empty);
            }
            Action::Undo => {
                if let Some(old) = r.draft.previous.pop() {
                    r.draft.marks = old;
                }
            }
            Action::ChooseMode(mode) => self.mode = mode,
            Action::Return => {
                if let Some(t) = r.draft.marks.start() {
                    r.seek(t);
                }
            }
            Action::MarkMoment => {
                if let Some(index) = r.selected {
                    r.moment(index, true);
                }
            }
            Action::Jump(index, clip) => r.moment(index, clip),
            Action::Next(back) => {
                if let Some(i) = r.neighbor(back) {
                    r.moment(i, false);
                }
            }
            Action::Keep
            | Action::Unkeep
            | Action::TagLive
            | Action::SplitLive
            | Action::Refresh
            | Action::Export
            | Action::Preview
            | Action::ShowInFolder => {
                unreachable!()
            }
        }
        self.notice.clear();
        cx.notify();
    }
}

#[derive(Clone, Copy)]
enum Action {
    Toggle,
    Step(f64),
    Seek(f64),
    MarkIn,
    MarkOut,
    Last30,
    Zoom,
    Clear,
    Keep,
    Unkeep,
    TagLive,
    SplitLive,
    Return,
    MarkMoment,
    Undo,
    ChooseMode(Mode),
    Preview,
    ShowInFolder,
    Jump(usize, bool),
    Next(bool),
    Refresh,
    Export,
}

fn editor_window(desk: Desk, cx: &mut App) -> Task<anyhow::Result<WindowHandle<Clipper>>> {
    let bounds = Bounds::centered(None, size(px(1240.), px(800.)), cx);
    let sample = desk.is_sample();
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(900.), px(570.))),
            app_id: Some("pepite-desktop".into()),
            ..Default::default()
        },
        move |window, cx| {
            let app = cx.new(|cx| Clipper::new(desk, window, cx));
            window.set_window_title(&Tab::Library.title(sample));
            window
                .subscribe(&app, cx, move |_, tab, window, _| window.set_window_title(&tab.title(sample)))
                .detach();
            app
        },
    )
}

fn main() -> anyhow::Result<()> {
    let desk = Desk::from_env()?;
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        editor_window(desk.clone(), cx).detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}
