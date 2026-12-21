mod cut;
mod desk;
mod montage;
mod player;
mod studio;
mod ui;

use std::{cell::Cell, rc::Rc, time::Duration};

use cut::{Drag, Marks, View};
use desk::{Desk, GameTimeline, Library, Mode, Recording, Selection};
use gpui::{prelude::*, *};
use player::{Command, Frame, Player};

struct Clipper {
    studio: Option<Entity<studio::Studio>>,
    focus: FocusHandle,
    desk: Desk,
    library: Library,
    current: Option<Review>,
    refreshing: Option<Task<()>>,
    mode: Mode,
    notice: Notice,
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
    moments_error: Option<String>,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    marks: Marks,
    previous: Vec<Marks>,
    zoom: Option<View>,
    _frames: Task<()>,
    timeline: Option<Task<()>>,
    probe: Option<Task<()>>,
    preview_error: Option<String>,
}

impl Review {
    fn selection(&self, mode: Mode) -> Option<Selection> {
        Some(Selection { part: self.recording.part.clone(), cut: self.marks.cut()?, mode })
    }

    fn cancel_probe(&mut self) {
        self.probe = None;
        self.preview_error = None;
    }

    fn view(&self) -> View {
        self.zoom.unwrap_or(View { start: 0., length: self.recording.duration })
    }

    fn set_view(&mut self, view: View) {
        self.zoom = (view.length < self.recording.duration).then_some(view);
    }

    fn reveal(&mut self, time: f64) {
        if let Some(view) = self.zoom
            && !view.contains(time)
        {
            self.set_view(View::around(time, view.length, self.recording.duration));
        }
    }

    fn position(&self) -> f64 {
        self.frame.as_ref().map_or(0., |f| self.player.position(f)).clamp(0., self.recording.duration)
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

    fn mark(&mut self, marks: Marks) {
        if self.marks != marks {
            self.previous.push(self.marks);
            self.marks = marks;
        }
    }

    fn neighbor(&self, back: bool) -> Option<usize> {
        let moments = &self.game.moments;
        let at = self.position();
        match (self.selected, back) {
            (Some(i), true) => i.checked_sub(1),
            (Some(i), false) => (i + 1 < moments.len()).then_some(i + 1),
            (None, true) => moments.partition_point(|m| m.t < at).checked_sub(1),
            (None, false) => {
                let i = moments.partition_point(|m| m.t <= at);
                (i < moments.len()).then_some(i)
            }
        }
    }

    fn moment(&mut self, index: usize, clip: bool) {
        let event = &self.game.moments[index];
        let duration = self.recording.duration;
        if clip {
            let marks = event.marks(duration);
            self.mark(marks);
            let start = marks.start().unwrap_or_default();
            if duration > 120. || self.zoom.is_some() {
                let middle = marks.cut().map_or(start, |c| start + c.length() / 2.);
                self.set_view(View::around(middle, 60., duration));
            }
            self.seek(start);
        } else {
            let time = event.lead_in().min(duration);
            if self.marks.cut().is_none() {
                if self.zoom.is_none() && duration > 120. {
                    self.set_view(View::around(time, 60., duration));
                }
                self.reveal(time);
            }
            self.player.send(Command::Seek(time));
            self.player.send(Command::Toggle);
        }
        self.selected = Some(index);
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
    }
}

impl Clipper {
    fn new(port: u16, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut app = Self {
            studio: None,
            focus,
            desk: Desk::new(port),
            library: Library::default(),
            current: None,
            refreshing: None,
            mode: Mode::Exact,
            notice: Notice::Idle,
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
            owner
                .read_with(cx, |app, _| app.studio.clone())
                .ok()
                .flatten()
                .is_none_or(|studio| studio.update(cx, |s, cx| s.can_close(cx)))
        });
        app.refresh(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(6)).await;
                if this
                    .update(cx, |app, cx| {
                        if app.studio.is_some() {
                            return;
                        }
                        if app.current.as_ref().is_some_and(|r| r.recording.live)
                            || app.current.is_none() && app.error.is_none()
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
        let list = cx.background_spawn(async move { desk.library() });
        self.refreshing = Some(cx.spawn(async move |this, cx| {
            let result = list.await;
            let _ = this.update(cx, |app, cx| {
                app.refreshing = None;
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
        self.library = library;
        self.error = None;
        let recordings = &self.library.recordings;
        if let Some(review) = &mut self.current
            && let Some(row) = recordings.iter().find(|row| row.part == review.recording.part)
        {
            review.recording = row.clone();
            self.load_timeline(cx);
        } else {
            self.open(recordings.iter().position(|r| r.duration > 0.), cx);
        }
    }

    fn open(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.drag = None;
        self.overview = Default::default();
        if let Some(old) = self.current.take().and_then(|r| r.frame) {
            cx.drop_image(old.pixels, None);
        }
        let Some(index) = index else { return };
        let recording = self.library.recordings[index].clone();
        let marks = if recording.live { Marks::Empty.mark_out(recording.duration) } else { Marks::Empty };
        let (player, updates) = player::open(self.desk.media(&recording.part), marks.start().unwrap_or(0.));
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
                                    && (review.selected.is_none() || review.marks.cut().is_none())
                                    && review.zoom.is_some_and(|view| view.contains(review.position()))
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
            moments_error: None,
            selected: None,
            scroll: UniformListScrollHandle::new(),
            marks,
            previous: Vec::new(),
            zoom: None,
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
        let request = cx.background_spawn(async move { desk.timeline(&part) });
        review.timeline = Some(cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |app, cx| {
                let Some(review) = &mut app.current else { return };
                review.timeline = None;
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
        if self.mode == Mode::Exact && !self.library.exact_cut {
            self.notice = Notice::Message("Restart the updated Pépite service to enable Exact cut.".into());
            cx.notify();
            return;
        }
        review.cancel_probe();
        if let Some(saved) = self.library.clips.iter().find(|clip| clip.matches(&selection)) {
            let text = format!("Already saved as {}", saved.file);
            if let Notice::Saved { file, message, .. } = &mut self.notice
                && *file == saved.file
            {
                *message = text;
            } else {
                self.notice = Notice::Message(text);
            }
            cx.notify();
            return;
        }
        self.refreshing = None;
        review.player.send(Command::Pause);
        self.notice = Notice::Saving;
        let desk = self.desk.clone();
        let save = cx.background_spawn(async move { desk.export(&selection) });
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
                        app.library.clips.insert(0, clip);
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

    fn act(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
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
            Action::MarkIn => r.mark(r.marks.mark_in(at, duration)),
            Action::MarkOut => r.mark(r.marks.mark_out(at)),
            Action::Last30 => r.mark(Marks::Empty.mark_out(at)),
            Action::Zoom => {
                if r.zoom.is_some() {
                    r.zoom = None;
                } else {
                    r.set_view(View::around(at, 60., duration));
                }
            }
            Action::Clear => {
                r.selected = None;
                r.mark(Marks::Empty);
            }
            Action::Undo => {
                if let Some(old) = r.previous.pop() {
                    r.marks = old;
                }
            }
            Action::ChooseMode(mode) => self.mode = mode,
            Action::Jump(index, clip) => r.moment(index, clip),
            Action::Next(back) => {
                if let Some(i) = r.neighbor(back) {
                    r.moment(i, false);
                }
            }
            Action::Refresh | Action::Export | Action::Preview | Action::ShowInFolder => unreachable!(),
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
    Undo,
    ChooseMode(Mode),
    Preview,
    ShowInFolder,
    Jump(usize, bool),
    Next(bool),
    Refresh,
    Export,
}

fn main() -> anyhow::Result<()> {
    let port = std::env::var("PEPITE_PORT")
        .or_else(|_| std::env::var("CLIPDESK_PORT"))
        .unwrap_or_else(|_| "8765".into())
        .parse()?;
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1240.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(900.), px(570.))),
                app_id: Some("pepite-desktop".into()),
                ..Default::default()
            },
            move |window, cx| {
                window.set_window_title("Pépite · Clipper");
                cx.new(|cx| Clipper::new(port, window, cx))
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}
