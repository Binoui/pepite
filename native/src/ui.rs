mod overview;
pub(super) use overview::Overview;

use crate::{
    Action, Clipper, Gesture, Mode, Notice, Review,
    cut::{Drag, View},
};
use gpui::{prelude::*, *};

pub(super) const BG: u32 = 0x121316;
pub(super) const PANEL: u32 = 0x1b1d21;
pub(super) const HOVER: u32 = 0x2d3037;
pub(super) const LINE: u32 = 0x32353b;
pub(super) const LIGHT: u32 = 0xeeeeec;
pub(super) const MUTED: u32 = 0xa2a7b0;
pub(super) const GOLD: u32 = 0xf3ba56;

fn clock(t: f64) -> String {
    let sec = t as u64;
    if sec >= 3600 {
        format!("{}:{:02}:{:02}", sec / 3600, sec / 60 % 60, sec % 60)
    } else {
        format!("{:02}:{:02}", sec / 60, sec % 60)
    }
}

pub(super) fn precise(t: f64) -> String {
    format!("{}.{:01}", clock(t), (t * 10.) as u64 % 10)
}

fn scroll_view(
    view: View,
    duration: f64,
    bounds: Bounds<Pixels>,
    ev: &ScrollEvent,
    marker: Option<f64>,
) -> View {
    let width = bounds.size.width;
    let delta = ev.delta.pixel_delta(px(40.));
    let horizontal = delta.x.abs() > delta.y.abs();
    if horizontal || ev.modifiers.shift {
        let distance = if horizontal { delta.x } else { delta.y };
        view.pan((-distance / width) as f64, duration)
    } else {
        let fraction = match marker {
            Some(time) => (time - view.start) / view.length,
            None => f64::from((ev.position.x - bounds.left()) / width),
        };
        let factor = (-0.004 * f64::from(delta.y)).exp();
        view.zoom_at(fraction, factor, duration)
    }
}

fn color(kind: &str) -> u32 {
    match kind {
        "kill" => GOLD,
        "tag" => 0x61d7a6,
        "death" => 0xf67b82,
        "boss" => 0xcda1fc,
        "interrupt" => 0x89bafa,
        "zone" => 0x8db6ce,
        "big" | "bomb" => 0xff9f64,
        _ => MUTED,
    }
}

pub(super) fn row() -> Div {
    div().flex().items_center()
}

pub(super) fn label(text: impl Into<SharedString>) -> Div {
    div().text_size(px(12.)).text_color(rgb(MUTED)).child(text.into())
}

fn heading(title: &'static str, count: usize) -> Div {
    row()
        .h(px(42.))
        .flex_none()
        .px_4()
        .justify_between()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(label(count.to_string()))
}

fn button(
    cx: &Context<Clipper>,
    title: &'static str,
    key: &'static str,
    action: Action,
    enabled: bool,
) -> Stateful<Div> {
    let primary = matches!(action, Action::Export);
    row()
        .id(title)
        .gap_2()
        .px_3()
        .h(px(33.))
        .flex_none()
        .rounded_md()
        .bg(rgb(if primary { GOLD } else { HOVER }))
        .text_color(rgb(if primary { BG } else { LIGHT }))
        .font_weight(FontWeight::MEDIUM)
        .child(title)
        .when(!key.is_empty(), |d| d.child(div().text_size(px(11.)).opacity(0.7).child(key)))
        .when(!enabled, |d| d.opacity(0.42))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(move |d| d.bg(rgb(if primary { 0xffcd70 } else { 0x40434b })))
                .on_click(cx.listener(move |app, _, _, cx| app.act(action, cx)))
        })
}

impl Clipper {
    fn library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drag = None;
        if let Some(r) = &mut self.current {
            r.cancel_probe();
            r.player.send(crate::Command::Pause);
        }
        let parent = cx.weak_entity();
        self.studio = Some(cx.new(|cx| crate::studio::Studio::new(parent, self.desk.clone(), window, cx)));
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        use Action::*;
        let key = ev.keystroke.key.as_str();
        let m = ev.keystroke.modifiers;
        if m.alt || m.platform {
            return;
        }
        let action = match (m.control, key) {
            (true, "q" | "w") => return window.remove_window(),
            (true, "2") => return self.library(window, cx),
            (true, "enter") => Export,
            (true, "z") => Undo,
            (false, "space") => Toggle,
            (false, "left") => Step(-1.),
            (false, "right") => Step(1.),
            (false, "j") => Step(-10.),
            (false, "l") => Step(10.),
            (false, "i") => MarkIn,
            (false, "o") => MarkOut,
            (false, "b") => Last30,
            (false, "escape") => Clear,
            (false, "e") => ChooseMode(Mode::Exact),
            (false, "f") => ChooseMode(Mode::Fast),
            (false, "p") => Preview,
            (false, "s") => ShowInFolder,
            (false, "z") => Zoom,
            (false, "n" | "N") => Next(m.shift),
            (false, "r") => Refresh,
            _ => return,
        };
        if !ev.is_held || matches!(action, Step(_)) {
            self.act(action, cx);
        }
    }

    fn recording_row(&self, i: usize, cx: &Context<Self>) -> Stateful<Div> {
        let r = &self.library.recordings[i];
        let active = self.current.as_ref().is_some_and(|v| v.recording.part == r.part);
        let part = if r.part.index > 0 { format!("  ·  Part {}", r.part.index + 1) } else { String::new() };
        let game = r.place.as_ref().unwrap_or(&r.game);
        row()
            .id(("recording", i))
            .w_full()
            .h(px(61.))
            .gap_3()
            .pr_4()
            .cursor_pointer()
            .bg(rgb(if active { 0x302b22 } else { PANEL }))
            .when(!active, |d| d.hover(|d| d.bg(rgb(HOVER))))
            .child(div().w(px(3.)).h_full().when(active, |d| d.bg(rgb(GOLD))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .when(active, |d| d.text_color(rgb(GOLD)))
                            .truncate()
                            .child(r.title.clone()),
                    )
                    .child(label(format!("{game}{part}")).truncate()),
            )
            .child(if r.live { label("LIVE").text_color(rgb(0xff8181)) } else { label(clock(r.duration)) })
            .when(
                r.duration > 0. && (!active || self.current.as_ref().is_some_and(|r| r.error.is_some())),
                |d| {
                    d.on_click(cx.listener(move |app, _, _, cx| {
                        app.notice.clear();
                        app.open(Some(i), cx)
                    }))
                },
            )
    }

    fn moment_row(review: &Review, i: usize, cx: &Context<Self>) -> Stateful<Div> {
        let moment = &review.game.moments[i];
        let selected = review.selected == Some(i);
        row()
            .id(("moment", i))
            .w_full()
            .h(px(55.))
            .pl_4()
            .pr_3()
            .gap_3()
            .when(selected, |d| d.bg(rgb(0x302b22)).text_color(rgb(GOLD)))
            .hover(|d| d.bg(rgb(0x272a30)))
            .child(div().size(px(7.)).flex_none().rounded_full().bg(rgb(color(&moment.kind))))
            .child(
                div()
                    .id(("jump", i))
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .child(div().truncate().child(moment.text.clone()))
                    .child(label(precise(moment.t)))
                    .on_click(cx.listener(move |app, _, _, cx| app.act(Action::Jump(i, false), cx))),
            )
            .child(
                row()
                    .id(("clip", i))
                    .px_2()
                    .py_1()
                    .text_size(px(12.))
                    .rounded_md()
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(0x434751))
                    .hover(|d| d.text_color(rgb(GOLD)).border_color(rgb(GOLD)))
                    .child("Clip")
                    .on_click(cx.listener(move |app, _, _, cx| app.act(Action::Jump(i, true), cx))),
            )
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let n = self.library.recordings.len();
        let moments = self.current.as_ref().map_or(0, |r| r.game.moments.len());
        let mut side = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(288.))
            .h_full()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(heading("Recordings", n));
        if n == 0 {
            side = side.child(
                label(if self.refreshing.is_some() { "Loading…" } else { "No recordings" }).px_4().pb_4(),
            );
        } else {
            side = side.child(
                uniform_list(
                    "recordings",
                    n,
                    cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                        range.map(|i| app.recording_row(i, cx)).collect()
                    }),
                )
                .h(px((n.min(4) * 61) as f32))
                .max_h(relative(0.36)),
            );
        }
        let can_jump = |back| self.current.as_ref().is_some_and(|r| r.neighbor(back).is_some());
        let moment_header = heading("Moments", moments).when(moments > 0, |d| {
            d.gap_2().child(
                row()
                    .flex_1()
                    .justify_end()
                    .gap_1()
                    .child(
                        button(cx, "Prev", "⇧N", Action::Next(true), can_jump(true))
                            .px_2()
                            .h(px(26.))
                            .text_size(px(12.)),
                    )
                    .child(
                        button(cx, "Next", "N", Action::Next(false), can_jump(false))
                            .px_2()
                            .h(px(26.))
                            .text_size(px(12.)),
                    ),
            )
        });
        side = side.child(div().mt_2().border_t_1().border_color(rgb(LINE)).child(moment_header));
        if let Some(review) = &self.current {
            if let Some(error) = &review.moments_error {
                side = side.child(label(error.clone()).px_4().pb_2());
            }
            if moments == 0 {
                side = side.child(
                    label(if review.timeline.is_some() {
                        "Reading game events…"
                    } else {
                        "No markers. Use I and O to mark a clip."
                    })
                    .px_4(),
                );
            } else {
                side = side.child(
                    uniform_list(
                        "moments",
                        moments,
                        cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                            let review = app.current.as_ref().unwrap();
                            range.map(|i| Self::moment_row(review, i, cx)).collect()
                        }),
                    )
                    .track_scroll(&review.scroll)
                    .flex_1(),
                );
            }
        }
        side
    }

    fn scrub(&mut self, x: Pixels, begin: bool, cx: &mut Context<Self>) {
        let bounds = self.track.get();
        if let Some(r) = &mut self.current
            && bounds.size.width > px(0.)
        {
            let ratio = (x - bounds.left()) / bounds.size.width;
            let view = r.view();
            let at = view.time(ratio as f64);
            if begin {
                let tolerance = view.length * (px(7.) / bounds.size.width) as f64;
                let drag = Drag::hit(r.marks, at, tolerance);
                if !matches!(drag, Drag::Seek) {
                    r.previous.push(r.marks);
                }
                self.drag = Some(Gesture::Edit(drag));
            }
            let drag = match self.drag {
                None | Some(Gesture::Game { .. }) => return,
                Some(Gesture::Edit(drag)) => drag,
                Some(Gesture::Pan { origin, down_x }) => {
                    r.set_view(origin.pan(((down_x - x) / bounds.size.width) as f64, r.recording.duration));
                    cx.notify();
                    return;
                }
            };
            r.cancel_probe();
            if let Some(marks) = drag.trim(at) {
                r.marks = marks;
                self.notice.clear();
            }
            r.seek(at);
            cx.notify();
        }
    }

    fn trim_timeline(&self, review: &Review, cx: &mut Context<Self>) -> Div {
        let view = review.view();
        let position = review.position();
        let marks = review.marks;
        let track = self.track.clone();
        let strip = canvas(
            move |bounds, _, _| track.set(bounds),
            move |bounds, _, win, _| {
                let x = |time: f64| {
                    bounds.left()
                        + bounds.size.width * ((time - view.start) / view.length).clamp(0., 1.) as f32
                };
                let mut draw = |left, y, width, height, color, radius| {
                    let rect = Bounds::new(point(left, bounds.top() + px(y)), size(width, px(height)));
                    win.paint_quad(fill(rect, rgb(color)).corner_radii(px(radius)));
                };
                draw(bounds.left(), 9., bounds.size.width, 22., 0x30343d, 4.);
                draw(bounds.left(), 9., x(position) - bounds.left(), 22., 0x484f5e, 4.);
                if let Some(cut) = marks.cut() {
                    let width = x(cut.end()) - x(cut.start());
                    draw(x(cut.start()), 9., width, 22., 0x6a4c26, 0.);
                    for y in [9., 29.] {
                        draw(x(cut.start()), y, width, 2., GOLD, 0.);
                    }
                }
                for i in 0..=48 {
                    let major = i % 6 == 0;
                    let time = view.time(i as f64 / 48.);
                    draw(
                        x(time),
                        1.,
                        px(1.),
                        if major { 6. } else { 3. },
                        if major { MUTED } else { 0x525965 },
                        0.,
                    );
                }
                for t in [marks.start(), marks.cut().map(|c| c.end())].into_iter().flatten() {
                    if view.contains(t) {
                        draw(x(t) - px(5.), 5., px(10.), 30., GOLD, 3.);
                        draw(x(t) - px(1.), 14., px(2.), 12., 0x80561d, 1.);
                    }
                }
                if view.contains(position) {
                    draw(x(position) - px(1.), 1., px(2.), 37., LIGHT, 0.);
                    draw(x(position) - px(5.), 0., px(10.), 6., LIGHT, 2.);
                }
            },
        )
        .size_full();
        div()
            .px_1()
            .on_scroll(cx.listener(|app, ev: &ScrollEvent, _, cx| {
                let bounds = app.track.get();
                let Some(r) = &mut app.current else { return };
                if app.drag.is_some() || bounds.size.width <= px(0.) {
                    return;
                }
                let view = scroll_view(r.view(), r.recording.duration, bounds, ev, None);
                r.set_view(view);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, ev: &MouseDownEvent, _, cx| {
                    if ev.modifiers.shift || ev.position.y >= app.track.get().bottom() {
                        let zoom = app.current.as_ref().and_then(|r| r.zoom);
                        app.drag = zoom.map(|origin| Gesture::Pan { origin, down_x: ev.position.x });
                    } else {
                        app.scrub(ev.position.x, true, cx);
                    }
                }),
            )
            .child(div().h(px(38.)).cursor_pointer().child(strip))
            .child(
                row()
                    .justify_between()
                    .when(review.zoom.is_some(), |d| d.cursor_grab())
                    .children((0..=4).map(|i| label(clock(view.time(i as f64 / 4.))))),
            )
    }

    fn editor(&self, r: &Review, window: &Window, cx: &mut Context<Self>) -> Div {
        use Action::*;
        let compact = window.viewport_size().width < px(1140.);
        let mut viewer = row().relative().flex_1().min_h_0().w_full().justify_center().bg(rgb(0x08090a));
        let ready = r.error.is_none() && r.frame.is_some();
        let playing = r.frame.as_ref().is_some_and(|f| !f.paused);
        if let Some(message) = &r.error {
            viewer = viewer.child(label(format!("{message}. Select the recording again to retry.")).px_4());
        } else if let Some(f) = &r.frame {
            viewer = viewer
                .child(img(f.pixels.clone()).absolute().size_full().object_fit(ObjectFit::Contain))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, cx.listener(|app, _, _, cx| app.act(Toggle, cx)));
        } else {
            viewer = viewer.child(label("Opening recording…"));
        }
        let cut = r.marks.cut();
        let range = match (r.marks.start(), cut) {
            (_, Some(c)) => {
                format!("{}  to  {}    ·    {:.1} s", precise(c.start()), precise(c.end()), c.length())
            }
            (Some(start), _) => format!("In  {}    ·    Set out to finish", precise(start)),
            _ => "Set in and out, or clip a moment".into(),
        };
        let hint = |key| if compact { "" } else { key };
        let control = |title, key, action| {
            button(cx, title, hint(key), action, ready).h(px(29.)).px_2().text_size(px(13.))
        };
        let controls = row()
            .gap_2()
            .child(div().mr_1().font_weight(FontWeight::SEMIBOLD).child("Video"))
            .child(
                row()
                    .gap_1()
                    .child(control("−10s", "J", Step(-10.)))
                    .child(control(if playing { "Pause" } else { "Play" }, "Space", Toggle).bg(rgb(0x3c414c)))
                    .child(control("+10s", "L", Step(10.))),
            )
            .child(
                row()
                    .gap_2()
                    .flex_1()
                    .justify_center()
                    .child(
                        div().text_size(px(15.)).font_weight(FontWeight::MEDIUM).child(precise(r.position())),
                    )
                    .when(!compact, |d| d.child(label(format!("/  {}", precise(r.recording.duration))))),
            )
            .when(r.recording.duration > 60. || r.zoom.is_some(), |d| {
                d.child(
                    control(if r.zoom.is_some() { "Show all" } else { "Zoom" }, "Z", Zoom)
                        .bg(rgb(PANEL))
                        .text_color(rgb(0xabc8f6)),
                )
            })
            .child(
                row()
                    .gap_1()
                    .child(control("Set in", "I", MarkIn))
                    .child(control("Set out", "O", MarkOut))
                    .child(control("Last 30s", "B", Last30)),
            );
        let mode_button = |mode, title, key| {
            control(title, key, ChooseMode(mode))
                .bg(rgb(BG))
                .text_color(rgb(MUTED))
                .when(self.mode == mode, |d| d.text_color(rgb(LIGHT)).bg(rgb(0x3b414d)))
        };
        let modes = row()
            .rounded_md()
            .p(px(2.))
            .bg(rgb(BG))
            .child(mode_button(Mode::Exact, "Exact cut", "E"))
            .child(mode_button(Mode::Fast, "Fast copy", "F"));
        let selection = row()
            .gap_2()
            .flex_1()
            .min_w_0()
            .justify_center()
            .child(
                div()
                    .text_size(px(13.))
                    .truncate()
                    .text_color(rgb(if r.marks.start().is_some() { GOLD } else { MUTED }))
                    .child(range),
            )
            .when(r.marks.start().is_some(), |d| {
                d.child(control("Clear", "Esc", Clear).bg(rgb(PANEL)).text_color(rgb(MUTED)))
            });
        let actions = row()
            .gap_2()
            .child(modes)
            .child(selection)
            .child(
                button(
                    cx,
                    if r.probe.is_some() { "Checking…" } else { "Preview" },
                    hint("P"),
                    Preview,
                    ready && cut.is_some() && r.probe.is_none(),
                )
                .px_2()
                .text_size(px(13.)),
            )
            .child(
                button(
                    cx,
                    "Export clip",
                    hint("Ctrl ↵"),
                    Export,
                    ready && cut.is_some() && !self.notice.saving(),
                )
                .text_size(px(13.)),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(viewer)
            .when(!r.game.moments.is_empty() || !r.game.activity.is_empty(), |d| {
                d.child(self.game_overview(r, window, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .py_2()
                    .px_4()
                    .bg(rgb(PANEL))
                    .flex_none()
                    .child(controls)
                    .child(self.trim_timeline(r, cx))
                    .child(actions)
                    .when(self.mode == Mode::Fast, |d| {
                        d.child(
                            label(
                                "Fast copy can include footage outside the marks. Preview before you export.",
                            )
                            .text_color(rgb(GOLD)),
                        )
                    }),
            )
    }
}

impl Render for Clipper {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(studio) = &self.studio {
            return div().size_full().child(studio.clone()).into_any_element();
        }
        let mut header = row()
            .h(px(55.))
            .flex_none()
            .px_4()
            .gap_3()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(div().text_size(px(22.)).text_color(rgb(GOLD)).child("◆"))
            .child(div().font_weight(FontWeight::BOLD).text_size(px(19.)).child("Pépite"))
            .child(label("/  Clipper"));
        if let Some(r) = &self.current {
            header = header.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_center()
                    .child(format!("{}    ·    {}", r.recording.game, r.recording.title)),
            );
        } else {
            header = header.child(div().flex_1());
        }
        header = header
            .child(
                row()
                    .id("library")
                    .h(px(33.))
                    .px_3()
                    .gap_2()
                    .bg(rgb(HOVER))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(0x40434b)))
                    .child("Library")
                    .child(label(format!("{}", self.library.clips.len())))
                    .on_click(cx.listener(|app, _, w, cx| app.library(w, cx))),
            )
            .child(button(
                cx,
                "Refresh",
                "R",
                Action::Refresh,
                self.refreshing.is_none() && !self.notice.saving(),
            ));
        let mut body = div().flex_1().min_w_0().flex().flex_col();
        if let Some(error) = &self.error {
            body = body.child(div().p_3().bg(rgb(0x492525)).child(error.clone()));
        }
        let status = match &self.notice {
            Notice::Idle => None,
            Notice::Saving => Some("Saving clip…"),
            Notice::Message(message) | Notice::Saved { message, .. } => Some(message.as_str()),
        };
        if let Some(status) = status {
            let mut banner = row()
                .flex_none()
                .gap_2()
                .px_4()
                .py_2()
                .bg(rgb(PANEL))
                .child(div().flex_1().min_w_0().child(status.to_owned()));
            if let Notice::Saved { showing, .. } = &self.notice {
                banner =
                    banner.child(button(cx, "Show in folder", "S", Action::ShowInFolder, showing.is_none()));
            }
            body = body.child(banner);
        }
        body = if let Some(r) = &self.current {
            if let Some(error) = &r.preview_error {
                body = body.child(div().p_3().bg(rgb(0x492525)).child(error.clone()));
            }
            body.child(self.editor(r, window, cx))
        } else {
            let message = if self.refreshing.is_some() {
                "Loading recordings…"
            } else if self.error.is_some() {
                "Refresh when the service is running."
            } else {
                "Import a recording with pepite open or try a sample with pepite desktop --sample"
            };
            body.child(row().flex_1().justify_center().child(message))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .text_color(rgb(LIGHT))
            .text_size(px(14.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(|app, ev: &MouseMoveEvent, window, cx| {
                if !ev.dragging() {
                    app.drag = None;
                } else if matches!(app.drag, Some(Gesture::Game { .. })) {
                    app.drag_game(ev.position, false, window, cx);
                } else if app.drag.is_some() {
                    app.scrub(ev.position.x, false, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, ev: &MouseUpEvent, window, cx| {
                    app.drag_game(ev.position, true, window, cx);
                    app.drag = None;
                }),
            )
            .on_mouse_up_out(MouseButton::Left, cx.listener(|app, _, _, _| app.drag = None))
            .child(header)
            .child(row().flex_1().min_h_0().items_stretch().child(self.sidebar(cx)).child(body))
            .into_any_element()
    }
}
