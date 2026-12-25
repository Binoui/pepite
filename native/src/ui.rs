mod library;
mod overview;
pub(super) use overview::Overview;

use crate::{
    Action, Clipper, Gesture, Mode, Notice, Review, Tab,
    cut::{Drag, View},
    library::Poster,
    studio::Target,
};
use gpui::{prelude::*, *};

pub(super) const BG: u32 = 0x101115;
pub(super) const PANEL: u32 = 0x1a1b20;
pub(super) const HOVER: u32 = 0x2d3037;
pub(super) const LINE: u32 = 0x32353b;
pub(super) const LIGHT: u32 = 0xf3f3f5;
pub(super) const MUTED: u32 = 0xa2a7b0;
pub(super) const GOLD: u32 = 0xffca5c;

pub(super) fn clock(t: f64) -> String {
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
        "kill" => LIGHT,
        "tag" => 0x61d7a6,
        "death" => 0xf67b82,
        "boss" => 0xcda1fc,
        "interrupt" => 0x89bafa,
        "zone" => 0x8db6ce,
        "big" | "bomb" => 0xff9f64,
        _ => MUTED,
    }
}

fn moment_kind_label(kind: &str) -> String {
    match kind {
        "kill" => "Kills".into(),
        "tag" => "Tags".into(),
        "death" => "Deaths".into(),
        "boss" => "Bosses".into(),
        "interrupt" => "Interrupts".into(),
        "big" => "Big hits".into(),
        "bomb" => "Bombs".into(),
        "zone" => "Zones".into(),
        other => other.to_owned(),
    }
}

pub(super) fn row() -> Div {
    div().flex().items_center()
}

pub(super) fn label(text: impl Into<SharedString>) -> Div {
    div().text_size(px(12.)).text_color(rgb(MUTED)).child(text.into())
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

fn icon(path: &str, size: f32, ink: u32) -> Svg {
    let source = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path stroke="white" fill="none" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d="{path}"/></svg>"#
    );
    svg().data(source.as_bytes()).size(px(size)).flex_none().text_color(rgb(ink))
}

pub(super) fn command(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    cx: &Context<Clipper>,
    run: impl Fn(&mut Clipper, &mut Context<Clipper>) + 'static,
) -> Stateful<Div> {
    row()
        .id(id)
        .flex_none()
        .justify_center()
        .gap_1()
        .px_3()
        .h(px(32.))
        .rounded_md()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .text_size(px(13.))
        .hover(|d| d.opacity(0.8))
        .child(title.into())
        .on_click(cx.listener(move |app, _, _, cx| run(app, cx)))
}

pub(super) fn primary(d: Stateful<Div>) -> Stateful<Div> {
    d.bg(rgb(GOLD)).text_color(rgb(BG)).font_weight(FontWeight::SEMIBOLD)
}

fn secondary(d: Stateful<Div>) -> Stateful<Div> {
    d.bg(rgb(0x22242a)).border_1().border_color(rgb(0x393c44))
}

pub(crate) enum Field {
    SingleLine(usize),
    Brief,
}

pub(crate) fn edit_text(value: &mut String, field: Field, event: &KeyDownEvent, cx: &mut App) {
    let (limit, multiline) = match field {
        Field::SingleLine(limit) => (limit, false),
        Field::Brief => (10_000, true),
    };
    let key = &event.keystroke;
    let more = match (key.modifiers.control, key.key.as_str()) {
        (true, "a") => return value.clear(),
        (true, "v") => cx.read_from_clipboard().and_then(|item| item.text()),
        (false, "backspace") => {
            value.pop();
            return;
        }
        (false, "space") => Some(" ".to_string()),
        (false, "enter") if multiline => Some("\n".into()),
        (false, _) if !key.modifiers.alt => key.key_char.clone(),
        _ => None,
    };
    if let Some(text) = more {
        value.extend(
            text.chars()
                .filter(|ch| !ch.is_control() || (multiline && *ch == '\n'))
                .take(limit.saturating_sub(value.chars().count())),
        );
    }
}

impl Clipper {
    fn header(&self, short: bool, cx: &Context<Self>) -> Div {
        use Tab::*;
        let nav = |tab, name: &'static str, path: &'static str| {
            let on = self.tab == tab;
            let ink = if on { GOLD } else { MUTED };
            row()
                .id(name)
                .justify_center()
                .h_full()
                .gap_2()
                .px_3()
                .text_color(rgb(ink))
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .cursor_pointer()
                .border_b_3()
                .border_color(if on { rgb(GOLD).into() } else { transparent_black() })
                .hover(|d| d.bg(rgb(0x212329)))
                .child(icon(path, 17., ink))
                .child(name)
                .on_click(cx.listener(move |app, _, _, cx| app.navigate(tab, cx)))
        };
        let brand = row().flex_1().gap_2()
            .child(div().relative().size(px(27.))
                .child(svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 28 28"><path d="M1 14 6 5 16 1 25 7 28 18 18 27 5 23Z"/></svg>"#).size_full().text_color(rgb(GOLD)))
                .child(svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 28 28"><path d="M16 1 6 5 1 14 11 11ZM11 11 25 7 20 17Z"/></svg>"#).absolute().inset_0().size_full().text_color(rgb(0xffebad)))
                .child(svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 28 28"><path d="M20 17 25 7 28 18 18 27 5 23 18 25Z"/></svg>"#).absolute().inset_0().size_full().text_color(rgb(0xe88724))))
            .child(div().font_weight(FontWeight::BOLD).text_size(px(21.)).child("Pépite"));
        let mut tools = row().flex_1().justify_end().gap_2();
        if self.tab == Library {
            if let Some(i) = self.library.recordings.iter().position(|r| r.duration >= 0.5) {
                tools = tools.child(
                    command("quick", "Last 30s", cx, move |app, cx| app.last_seconds(i, cx))
                        .text_color(rgb(MUTED))
                        .px_2(),
                );
            }
            tools =
                tools.child(
                    secondary(command("import", "Import", cx, |app, cx| app.import_recording(cx)))
                        .child(icon("M3 9V5h6l2 2h10v13H3v-4 M2 13h11m-3-3 3 3-3 3", 16., LIGHT)),
                );
        } else if self.library.recordings.iter().any(|r| r.live) {
            tools = tools
                .child(div().rounded_full().size(px(6.)).bg(rgb(0xff6a69)))
                .child(label("Recording"))
                .child(
                    secondary(command("live-tag", "Tag", cx, |app, cx| app.act(Action::TagLive, cx)))
                        .h(px(26.))
                        .px_2()
                        .text_size(px(12.)),
                )
                .child(
                    secondary(command("live-split", "Split", cx, |app, cx| app.act(Action::SplitLive, cx)))
                        .h(px(26.))
                        .px_2()
                        .text_size(px(12.)),
                );
        }
        let refresh = command("refresh", "", cx, |app, cx| app.refresh(cx))
            .px_2()
            .child(icon("M4 13a8 8 0 1 0 2-6l-2 2 M4 3v6h6", 16., MUTED))
            .when(self.refreshing.is_some(), |d| d.opacity(0.5));
        row().h(px(if short {46.} else {60.})).px_5().flex_none()
            .bg(rgb(0x17181c)).border_b_1().border_color(rgb(LINE))
            .child(brand).child(row().gap_3().h_full()
                .child(nav(Library,"Library","M3 4v16 M8 4v16 M13 7v13 M16 4l5 15"))
                .child(nav(Clip,"Clip","M8 6a3 3 0 1 0-6 0 3 3 0 0 0 6 0 M8 18a3 3 0 1 0-6 0 3 3 0 0 0 6 0 M7 16 20 3 M7 8l13 13"))
                .child(nav(Studio,"Studio","M3 10h18v11H3Z M3 10 2 6 19 2l1 4Z M7 5l4 3 M13 4l4 3")))
            .child(tools.child(refresh))
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        use Action::*;
        let key = ev.keystroke.key.as_str();
        let m = ev.keystroke.modifiers;
        if m.platform {
            return;
        }
        if self.close_warning.is_some() {
            if matches!(key, "escape" | "enter") {
                self.close_warning = None;
                cx.notify();
            }
            return;
        }
        if m.control && matches!(key, "w" | "q") {
            if self.can_close(cx) {
                window.remove_window()
            }
            return;
        }
        if m.control && !m.alt {
            match key {
                "1" => return self.navigate(Tab::Library, cx),
                "2" => return self.navigate(Tab::Clip, cx),
                "3" => return self.navigate(Tab::Studio, cx),
                "i" if !self.studio.read(cx).busy() => return self.import_recording(cx),
                "g" if self.tab == Tab::Clip => return self.sync_log(cx),
                _ => {}
            }
        }
        if m.alt && key == "f10" && !ev.is_held && !self.studio.read(cx).busy() {
            if let Some(i) = self.library.recordings.iter().position(|r| r.duration >= 0.5) {
                self.last_seconds(i, cx);
            }
            return;
        }
        if key == "escape" && self.ingest.dismiss(self.tab) {
            cx.notify();
            return;
        }
        if self.tab == Tab::Studio {
            self.studio.update(cx, |studio, cx| studio.key(ev, window, cx));
            return;
        }
        if self.tab == Tab::Library {
            self.library_key(ev, cx);
            return;
        }
        if self.naming {
            if matches!(key, "enter" | "escape") {
                self.naming = false;
            } else if let Some(r) = &mut self.current {
                edit_text(&mut r.draft.title, Field::SingleLine(100), ev, cx);
            }
            cx.notify();
            return;
        }
        if m.alt {
            return;
        }
        let action = match (m.control, key) {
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
            (false, "c") => MarkMoment,
            (false, "escape") => return self.navigate(Tab::Library, cx),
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

    fn moment_row(review: &Review, i: usize, cx: &Context<Self>) -> Stateful<Div> {
        let moment = &review.game.moments[i];
        let selected = review.selected == Some(i);
        row()
            .id(("moment", i))
            .w_full()
            .h(px(48.))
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

    fn sidebar(&self, r: &Review, compact: bool, cx: &Context<Self>) -> Div {
        let moments = r.visible_moments().collect::<Vec<_>>();
        let mut present: Vec<String> = Vec::new();
        for kind in ["kill", "tag", "interrupt", "death", "boss", "big", "bomb", "zone"] {
            if r.game.moments.iter().any(|m| m.kind == kind) {
                present.push(kind.to_owned());
            }
        }
        for m in &r.game.moments {
            if !present.iter().any(|k| k == &m.kind) {
                present.push(m.kind.clone());
            }
        }
        let mut filters = row().flex_wrap().gap_1().px_3().pb_1();
        let all_active = r.filter.is_none();
        filters = filters.child(
            command("filter-all", "All", cx, |app, cx| {
                if let Some(review) = &mut app.current {
                    review.filter = None;
                    review.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            })
            .h(px(25.))
            .px_2()
            .text_size(px(12.))
            .when(all_active, |d| d.bg(rgb(HOVER)))
            .when(!all_active, |d| d.text_color(rgb(MUTED))),
        );
        for (idx, kind) in present.into_iter().enumerate() {
            let text = moment_kind_label(&kind);
            let active = r.filter.as_deref() == Some(kind.as_str());
            let target = kind.clone();
            filters = filters.child(
                command(("filter-kind", idx), text, cx, move |app, cx| {
                    if let Some(review) = &mut app.current {
                        review.filter = Some(target.clone());
                        review.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    }
                })
                .h(px(25.))
                .px_2()
                .text_size(px(12.))
                .when(active, |d| d.bg(rgb(HOVER)))
                .when(!active, |d| d.text_color(rgb(MUTED))),
            );
        }
        let mut side = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(if compact { 244. } else { 278. }))
            .h_full()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .rounded_lg()
            .overflow_hidden()
            .child(
                row()
                    .h(px(40.))
                    .flex_none()
                    .px_3()
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Moments"))
                    .child(label(moments.len().to_string()).flex_1())
                    .child(
                        button(cx, "‹", "", Action::Next(true), r.neighbor(true).is_some()).px_2().h(px(24.)),
                    )
                    .child(
                        button(cx, "›", "", Action::Next(false), r.neighbor(false).is_some())
                            .px_2()
                            .h(px(24.)),
                    ),
            );
        if !r.game.moments.is_empty() {
            side = side.child(filters);
        }
        if let Some(error) = &r.moments_error {
            side = side.child(label(error.clone()).px_3());
        }
        if moments.is_empty() {
            side = side.child(
                label(if !r.recording.sync_error.is_empty() {
                    r.recording.sync_error.clone()
                } else if r.timeline.is_some() {
                    "Reading game events…".into()
                } else if r.filter.is_some() {
                    "No matching moments".into()
                } else {
                    "No moments yet. Use I and O to mark your cut.".into()
                })
                .px_3()
                .py_2()
                .flex_1(),
            );
            if r.recording.imported && !r.recording.synced() {
                side = side.child(
                    secondary(command("sync-log", "Sync WoW log", cx, |app, cx| app.sync_log(cx))).m_2(),
                );
            }
        } else {
            side = side.child(
                uniform_list(
                    "moments",
                    moments.len(),
                    cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                        let review = app.current.as_ref().unwrap();
                        range.map(|i| Self::moment_row(review, moments[i], cx)).collect()
                    }),
                )
                .track_scroll(&r.scroll)
                .flex_1()
                .min_h_0(),
            );
            side = side.child(
                button(cx, "Mark this play", "C", Action::MarkMoment, r.selected.is_some())
                    .mx_2()
                    .my_2()
                    .h(px(29.))
                    .justify_center()
                    .text_color(rgb(GOLD))
                    .bg(rgb(0x342c1c)),
            );
        }
        if r.recording.imported
            && let Some(sync) = &r.recording.sync
        {
            let can_align = self.paused_sync_time(&r.recording.part).is_some() && !self.ingest.busy();
            side = side.child(
                div()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(label(format!("Synced at {}", precise(sync.video_t))))
                    .child(label(sync.anchor.clone()).truncate())
                    .child(
                        row()
                            .mt_1()
                            .gap_1p5()
                            .child(
                                secondary(command("align-log", "Align to frame", cx, |app, cx| {
                                    app.adjust_sync_log(cx)
                                }))
                                .flex_1()
                                .h(px(25.))
                                .text_size(px(11.))
                                .when(!can_align, |d| d.opacity(0.45)),
                            )
                            .child(
                                secondary(command("detach-log", "Detach", cx, |app, cx| {
                                    app.detach_sync_log(cx)
                                }))
                                .h(px(25.))
                                .px_2()
                                .text_size(px(11.))
                                .text_color(rgb(MUTED)),
                            ),
                    ),
            );
        }
        side
    }

    fn filmstrip(r: &Review) -> Vec<Poster> {
        if r.thumbnails.is_empty() {
            return vec![];
        }
        (0..12)
            .map(|i| {
                let at = r.view().time((i as f64 + 0.5) / 12.);
                let index = r.thumbnails.partition_point(|&t| t <= at).saturating_sub(1);
                Poster::Recording(r.recording.part.clone(), r.recording.first + index)
            })
            .collect()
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
                let drag = Drag::hit(r.draft.marks, at, tolerance);
                if !matches!(drag, Drag::Seek) {
                    r.draft.previous.push(r.draft.marks);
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
                r.draft.marks = marks;
                self.notice.clear();
            }
            r.seek(at);
            cx.notify();
        }
    }

    fn trim_timeline(&self, review: &Review, cx: &mut Context<Self>) -> Div {
        let view = review.view();
        let position = review.position();
        let marks = review.draft.marks;
        let track = self.track.clone();
        let strip = canvas(
            move |bounds, _, _| track.set(bounds),
            move |bounds, _, win, _| {
                let x = |time: f64| {
                    bounds.left()
                        + bounds.size.width * ((time - view.start) / view.length).clamp(0., 1.) as f32
                };
                let mut draw = |left, y, width, height, color: Rgba, radius| {
                    let rect = Bounds::new(point(left, bounds.top() + px(y)), size(width, px(height)));
                    win.paint_quad(fill(rect, color).corner_radii(px(radius)));
                };
                draw(bounds.left(), 0., bounds.size.width, 38., rgba(0x10111578), 4.);

                if let Some(cut) = marks.cut() {
                    let width = x(cut.end()) - x(cut.start());
                    draw(x(cut.start()), 0., width, 38., rgba(0xffca5c28), 0.);
                    for y in [0., 36.] {
                        draw(x(cut.start()), y, width, 2., rgb(GOLD), 0.);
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
                        rgb(if major { MUTED } else { 0x525965 }),
                        0.,
                    );
                }
                for t in [marks.start(), marks.cut().map(|c| c.end())].into_iter().flatten() {
                    if view.contains(t) {
                        draw(x(t) - px(5.), 0., px(10.), 38., rgb(GOLD), 3.);
                        draw(x(t) - px(1.), 14., px(2.), 12., rgb(0x80561d), 1.);
                    }
                }
                if view.contains(position) {
                    draw(x(position) - px(1.), 1., px(2.), 37., rgb(LIGHT), 0.);
                    draw(x(position) - px(5.), 0., px(10.), 6., rgb(LIGHT), 2.);
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full();
        let images = Self::filmstrip(review);
        let film = row()
            .size_full()
            .bg(rgb(PANEL))
            .children(images.iter().map(|key| self.photo(key).rounded_none().flex_1().h_full()));
        div()
            .flex_none()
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
                        let zoom = app.current.as_ref().and_then(|r| r.draft.zoom);
                        app.drag = zoom.map(|origin| Gesture::Pan { origin, down_x: ev.position.x });
                    } else {
                        app.scrub(ev.position.x, true, cx);
                    }
                }),
            )
            .child(
                div()
                    .relative()
                    .h(px(38.))
                    .rounded_md()
                    .overflow_hidden()
                    .cursor_pointer()
                    .child(film)
                    .child(strip),
            )
            .child(
                row()
                    .justify_between()
                    .when(review.draft.zoom.is_some(), |d| d.cursor_grab())
                    .children((0..=4).map(|i| label(clock(view.time(i as f64 / 4.))))),
            )
    }

    fn editor(&self, r: &Review, window: &Window, cx: &mut Context<Self>) -> Div {
        use Action::*;
        let short = window.viewport_size().height < px(690.);
        let compact = short || window.viewport_size().width < px(1140.);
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
        let cut = r.draft.marks.cut();
        let range = match (r.draft.marks.start(), cut) {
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
        let mut toolbar = row()
            .gap_3()
            .flex_none()
            .h(px(if short { 39. } else { 50. }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(17.))
                    .child(r.recording.place.clone().unwrap_or_else(|| r.recording.label())),
            )
            .child(
                label(if r.recording.place.is_some() {
                    format!("{}  ·  {}", r.recording.label(), r.recording.game)
                } else {
                    r.recording.game.clone()
                })
                .min_w_0()
                .truncate()
                .flex_1(),
            );
        if r.recording.can_keep() && cut.is_some() {
            toolbar = toolbar.child(
                button(
                    cx,
                    if self.keeping.is_some() { "Keeping…" } else { "Keep range" },
                    "",
                    Keep,
                    self.keeping.is_none(),
                )
                .bg(rgb(BG))
                .text_color(rgb(MUTED)),
            );
        } else if r.recording.kept {
            toolbar = toolbar.child(
                button(
                    cx,
                    if self.keeping.is_some() { "Updating…" } else { "Unkeep" },
                    "",
                    Unkeep,
                    self.keeping.is_none(),
                )
                .bg(rgb(BG))
                .text_color(rgb(MUTED)),
            );
        }
        toolbar = toolbar
            .child(button(cx, "Undo", hint("Ctrl Z"), Undo, !r.draft.previous.is_empty()).px_2().bg(rgb(BG)));
        let player = row()
            .h(px(if short { 36. } else { 44. }))
            .flex_none()
            .gap_2()
            .px_2()
            .bg(rgb(PANEL))
            .child(control("−10s", "", Step(-10.)).bg(rgb(PANEL)))
            .child(control(if playing { "Pause" } else { "Play" }, "", Toggle))
            .child(control("+10s", "", Step(10.)).bg(rgb(PANEL)))
            .child(
                row()
                    .gap_2()
                    .flex_1()
                    .justify_center()
                    .child(div().font_weight(FontWeight::MEDIUM).child(precise(r.position())))
                    .child(label(format!("/  {}", clock(r.recording.duration)))),
            )
            .child(control("Last 30s", "B", Last30).bg(rgb(PANEL)));
        let upper = row()
            .flex_1()
            .min_h_0()
            .gap_4()
            .items_stretch()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .rounded_lg()
                    .overflow_hidden()
                    .child(viewer)
                    .child(player),
            )
            .child(self.sidebar(r, compact, cx));
        let controls = row()
            .gap_2()
            .h(px(34.))
            .flex_none()
            .child(div().mr_1().font_weight(FontWeight::SEMIBOLD).child("Video trim"))
            .when(r.recording.duration > 60. || r.draft.zoom.is_some(), |d| {
                d.child(
                    control(if r.draft.zoom.is_some() { "Show all" } else { "Zoom" }, "Z", Zoom)
                        .bg(rgb(BG))
                        .text_color(rgb(MUTED)),
                )
            })
            .child(div().flex_1())
            .when(r.draft.marks.start().is_some(), |d| {
                d.child(control("Return to cut", "", Return).bg(rgb(BG)).text_color(rgb(GOLD)))
            })
            .child(control("Set start", "I", MarkIn))
            .child(control("Set end", "O", MarkOut));
        let modes = row().gap_1().rounded_md().p(px(2.)).bg(rgb(BG)).children(
            [(Mode::Exact, "Exact cut", "E"), (Mode::Fast, "Fast copy", "F")].map(|(mode, title, key)| {
                control(title, key, ChooseMode(mode))
                    .bg(rgb(BG))
                    .text_color(rgb(MUTED))
                    .when(self.mode == mode, |d| d.bg(rgb(0x363942)).text_color(rgb(LIGHT)))
            }),
        );
        let name = if self.naming {
            format!("{}│", r.draft.title)
        } else if r.draft.title.is_empty() {
            "Name clip".into()
        } else {
            r.draft.title.clone()
        };
        let actions = row()
            .gap_2()
            .flex_none()
            .pt_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(if r.draft.marks.start().is_some() { GOLD } else { MUTED }))
                            .child(range),
                    )
                    .when(self.mode == Mode::Fast, |d| {
                        d.child(label("Fast copy can include footage outside the marks.").truncate())
                    }),
            )
            .when(r.draft.marks.start().is_some(), |d| {
                d.child(control("Clear", "", Clear).bg(rgb(BG)).text_color(rgb(MUTED)))
            })
            .when(cut.is_some(), |d| {
                d.child(
                    command("name-clip", name, cx, |app, cx| {
                        app.naming = true;
                        cx.notify()
                    })
                    .max_w(px(if compact { 110. } else { 185. }))
                    .truncate()
                    .text_color(rgb(if self.naming { GOLD } else { MUTED }))
                    .bg(rgb(PANEL)),
                )
            })
            .child(modes)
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
            .px(px(if compact { 18. } else { 28. }))
            .pb(px(if short { 8. } else { 15. }))
            .child(toolbar)
            .child(upper)
            .child(self.game_overview(r, window, cx))
            .child(controls)
            .child(self.trim_timeline(r, cx))
            .child(actions)
    }

    fn close_dialog(&self, warning: &'static str, cx: &Context<Self>) -> Div {
        let cancel = primary(command("cancel-close", "Keep editing", cx, |app, cx| {
            app.close_warning = None;
            cx.notify();
        }));
        let discard = row()
            .id("discard-close")
            .rounded_md()
            .h(px(32.))
            .px_3()
            .cursor_pointer()
            .text_color(rgb(0xff9d98))
            .hover(|d| d.bg(rgb(HOVER)))
            .child("Discard and close")
            .on_click(|_, w, _| w.remove_window());
        row().absolute().inset_0().occlude().justify_center().bg(rgba(0x040507b8)).child(
            div()
                .w(px(416.))
                .rounded_xl()
                .border_1()
                .border_color(rgb(LINE))
                .p_5()
                .bg(rgb(PANEL))
                .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child("Close Pépite?"))
                .child(div().mt_2().child(warning))
                .child(label("Saved clips and projects stay in Library."))
                .child(row().mt_5().gap_3().justify_end().child(discard).child(cancel)),
        )
    }

    fn status(&self, cx: &Context<Self>) -> Option<Div> {
        let message = match &self.notice {
            Notice::Idle => return None,
            Notice::Saving => "Saving clip…",
            Notice::Message(text) | Notice::Saved { message: text, .. } => text,
        };
        let mut line = row()
            .gap_2()
            .flex_none()
            .px_4()
            .py_1()
            .bg(rgb(PANEL))
            .child(div().flex_1().min_w_0().truncate().child(message.to_owned()));
        if let Notice::Saved { file, showing, .. } = &self.notice {
            let new = file.clone();
            let add = file.clone();
            line = line
                .child(button(cx, "Show in folder", "S", Action::ShowInFolder, showing.is_none()))
                .child(command("saved-project", "New montage", cx, move |app, cx| {
                    app.compose(Target::New, vec![new.clone()], cx)
                }));
            if self.studio.read(cx).active().is_some() {
                line = line.child(secondary(command("add-saved", "Add to montage", cx, move |app, cx| {
                    app.compose(Target::Active, vec![add.clone()], cx)
                })));
            }
        }
        Some(line.when(!self.notice.saving(), |d| {
            d.child(command("dismiss", "×", cx, |app, cx| {
                app.notice.clear();
                cx.notify()
            }))
        }))
    }
}

impl Render for Clipper {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let short = w.viewport_size().height < px(690.);
        let mut root = div()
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
                    app.browser.scrubbing = false;
                } else if matches!(app.drag, Some(Gesture::Game { .. })) {
                    app.drag_game(ev.position, false, window, cx);
                } else if app.drag.is_some() {
                    app.scrub(ev.position.x, false, cx);
                } else if app.browser.scrubbing {
                    app.scrub_saved(ev.position.x, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, ev: &MouseUpEvent, window, cx| {
                    app.drag_game(ev.position, true, window, cx);
                    app.drag = None;
                    app.browser.scrubbing = false
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, _, _| {
                    app.drag = None;
                    app.browser.scrubbing = false
                }),
            )
            .on_drop(cx.listener(|app, files: &ExternalPaths, _, cx| {
                if app.close_warning.is_some() {
                    return;
                }
                if let [file] = files.paths() {
                    app.choose_video(file.clone(), None, cx);
                } else {
                    app.notice = Notice::Message("Drop one MP4 or MKV at a time.".into());
                    cx.notify();
                }
            }))
            .child(self.header(short, cx));
        for error in &self.startup_issues {
            root = root.child(div().px_4().py_2().bg(rgb(0x492525)).child(error.clone()));
        }
        if let Some(error) = &self.error {
            root = root.child(div().px_4().py_2().bg(rgb(0x492525)).child(error.clone()));
        }
        if self.tab != Tab::Studio {
            root = root.children(self.status(cx));
        }
        root = root.children(self.ingest_panel(cx));
        let body = div().flex().flex_col().flex_1().min_h_0().w_full();
        let body = match self.tab {
            Tab::Library if !self.browser.loaded => {
                body.items_center().justify_center().child(label(if self.error.is_some() {
                    "Could not open the library. Check your folders and refresh."
                } else {
                    "Opening Library…"
                }))
            }
            Tab::Library => body.child(self.library_view(w, cx)),
            Tab::Clip => {
                if let Some(r) = &self.current {
                    let keys = Self::filmstrip(r);
                    self.load_posters(keys, cx);
                    let r = self.current.as_ref().unwrap();
                    body.when_some(r.preview_error.as_ref(), |d, e| {
                        d.child(div().p_2().bg(rgb(0x492525)).child(e.clone()))
                    })
                    .child(self.editor(r, w, cx))
                } else {
                    body.child(self.empty_library(
                        "Choose a recording",
                        "Import an MP4 or MKV to mark your first cut.",
                        cx,
                    ))
                }
            }
            Tab::Studio => {
                let studio = self.studio.read(cx);
                if studio.active().is_some() || studio.busy() || !studio.message().is_empty() {
                    body.child(self.studio.clone())
                } else {
                    body.child(self.empty_library(
                        "Create a montage",
                        "Choose clips in Library or reopen a project.",
                        cx,
                    ))
                }
            }
        };
        root.child(body)
            .when_some(self.close_warning, |root, warning| root.child(self.close_dialog(warning, cx)))
    }
}
