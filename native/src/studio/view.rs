use super::*;
use crate::{
    montage::MIN_CUT,
    ui::{BG, Field, GOLD, HOVER, LIGHT, LINE, MUTED, PANEL, clock, edit_text, label, precise, row},
};
use StudioAction::*;

fn button(cx: &Context<Studio>, name: &'static str, action: StudioAction, enabled: bool) -> Stateful<Div> {
    let primary = matches!(action, Export);
    row()
        .id(name)
        .h(px(32.))
        .px_2()
        .flex_none()
        .justify_center()
        .text_size(px(12.))
        .rounded_md()
        .bg(rgb(if primary { GOLD } else { HOVER }))
        .text_color(rgb(if primary { BG } else { LIGHT }))
        .font_weight(FontWeight::MEDIUM)
        .child(name)
        .when(!enabled, |d| d.opacity(0.38))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(move |d| d.bg(rgb(if primary { 0xffcd70 } else { 0x40434b })))
                .on_click(cx.listener(move |s, _, _, cx| s.act(action, cx)))
        })
}

fn stamp(seconds: f64) -> String {
    let rounded = (seconds * 10.).round() / 10.;
    if rounded.fract() == 0. { clock(rounded) } else { precise(rounded) }
}

impl Editor {
    fn clip_title(&self, file: &str) -> String {
        self.titles.get(file).cloned().unwrap_or_else(|| file.to_owned())
    }
}

impl Studio {
    pub fn key(&mut self, ev: &KeyDownEvent, _w: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let m = ev.keystroke.modifiers;
        if self.busy() || m.platform {
            return;
        }
        if let Some(title) = &mut self.rename {
            match key {
                "escape" => self.rename = None,
                "enter" => self.finish_name(),
                _ => edit_text(title, Field::SingleLine(200), ev, cx),
            }
            cx.notify();
            return;
        }
        if self.inspector == Inspector::Brief
            && let Some(e) = &mut self.editor
        {
            if key == "escape" {
                let tab = if e.prompt.is_some() { Inspector::Brief } else { Inspector::Cut };
                self.act(Inspect(tab), cx);
                return;
            }
            if e.prompt.is_none() && !(m.control && matches!(key, "s" | "enter")) {
                self.message.clear();
                edit_text(&mut e.brief, Field::Brief, ev, cx);
                cx.notify();
                return;
            }
        }
        let selected = self.editor.as_ref().map_or(0, |e| e.timeline.selected());
        let action = match (m.control, m.alt, key) {
            (true, false, "enter") => Export,
            (true, false, "s") => Save,
            (true, false, "z") if !m.shift => Change(Edit::Undo),
            (true, false, "z" | "y") => Change(Edit::Redo),
            (true, false, "d") => Change(Edit::Duplicate),
            (false, true, "left") => Change(Edit::Move(selected.saturating_sub(1))),
            (false, true, "right") => Change(Edit::Move(selected + 1)),
            (false, false, "left") => Step(-1.),
            (false, false, "right") => Step(1.),
            (false, false, "space") => Toggle,
            (false, false, "home") => Home,
            (false, false, "i") => In,
            (false, false, "o") => Out,
            (false, false, "f2") => Rename,
            (false, false, "delete" | "backspace") => Change(Edit::Remove),
            (false, false, "escape") => Back,
            _ => return,
        };
        if !ev.is_held || matches!(action, Step(_)) {
            self.act(action, cx)
        }
    }

    fn header(&self, e: &Editor, compact: bool, cx: &Context<Self>) -> Div {
        let t = &e.timeline;
        let ready = !self.busy();
        row()
            .h(px(54.))
            .flex_none()
            .gap_2()
            .child(
                row()
                    .id("title")
                    .min_w_0()
                    .cursor_pointer()
                    .gap_2()
                    .hover(|d| d.text_color(rgb(GOLD)))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(if compact { 17. } else { 19. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(
                                self.rename
                                    .as_ref()
                                    .map_or_else(|| e.title.clone(), |name| format!("{name}│")),
                            ),
                    )
                    .child(label("✎").flex_none())
                    .on_click(cx.listener(|s, _, _, cx| s.act(Rename, cx))),
            )
            .child(label(if e.dirty() || self.rename.is_some() { "Unsaved" } else { "✓  Saved" }).flex_none())
            .child(div().flex_1())
            .child(button(cx, "Undo", Change(Edit::Undo), ready && t.can_undo()).bg(rgb(BG)))
            .child(button(cx, "Redo", Change(Edit::Redo), ready && t.can_redo()).bg(rgb(BG)))
            .child(button(cx, "Save", Save, ready))
            .child(button(cx, "Export MP4", Export, ready).px_3())
    }

    fn scrub(&mut self, x: Pixels, start: bool, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        if start {
            self.finish_name();
        }
        let Some(e) = &mut self.editor else { return };
        let b = self.trim.get();
        let frac = ((x - b.left()) / b.size.width).clamp(0., 1.) as f64;
        if start {
            e.send(Command::Pause);
        }
        let t = &e.timeline;
        let at = frac * t.source_length();
        let cut = t.active();
        let left = if start {
            (at - cut.start).abs() < (at - cut.end).abs()
        } else {
            matches!(self.drag, Some(Edit::TrimIn(_)))
        };
        self.drag = Some(if left {
            Edit::TrimIn(at.min(cut.end - MIN_CUT))
        } else {
            Edit::TrimOut(at.max(cut.start + MIN_CUT))
        });
        cx.notify();
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.drag.take() {
            self.message.clear();
            self.change(edit, cx);
            cx.notify();
        }
    }

    fn trim_bar(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let t = &e.timeline;
        let cut = t.active();
        let a = if let Some(Edit::TrimIn(a)) = self.drag { a } else { cut.start };
        let b = if let Some(Edit::TrimOut(b)) = self.drag { b } else { cut.end };
        let full = t.source_length();
        let track = self.trim.clone();
        let strip = canvas(
            move |bounds, _, _| track.set(bounds),
            move |bounds, _, w, _| {
                let x = |t: f64| bounds.left() + bounds.size.width * (t / full) as f32;
                let mut draw = |left, y, width, h, color| {
                    w.paint_quad(fill(
                        Bounds::new(point(left, bounds.top() + px(y)), size(width, px(h))),
                        rgb(color),
                    ))
                };
                draw(bounds.left(), 9., bounds.size.width, 10., LINE);
                draw(x(a), 9., x(b) - x(a), 10., 0x806945);
                draw(x(a) - px(4.), 4., px(8.), 20., GOLD);
                draw(x(b) - px(4.), 4., px(8.), 20., GOLD);
            },
        )
        .size_full();
        div()
            .mt_3()
            .child(row().justify_between().child(label("Source trim")).child(label(stamp(b - a))))
            .child(
                div()
                    .h(px(30.))
                    .px_1()
                    .cursor_pointer()
                    .child(strip)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, ev: &MouseDownEvent, _, cx| s.scrub(ev.position.x, true, cx)),
                    )
                    .on_mouse_move(cx.listener(|s, ev: &MouseMoveEvent, _, cx| {
                        if matches!(s.drag, Some(Edit::TrimIn(_) | Edit::TrimOut(_))) {
                            s.scrub(ev.position.x, false, cx)
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, cx| s.finish_drag(cx)))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|s, _, _, cx| s.finish_drag(cx))),
            )
            .child(
                row()
                    .gap_2()
                    .justify_between()
                    .child(label(stamp(a)))
                    .child(button(cx, "Reset", Change(Edit::Reset), true).h(px(24.)).bg(rgb(PANEL)))
                    .child(label(stamp(b))),
            )
    }

    fn inspector(&self, e: &Editor, compact: bool, cx: &Context<Self>) -> Div {
        let t = &e.timeline;
        let i = t.selected();
        let n = t.cuts().len();
        let tabs = row().pb_2().border_b_1().border_color(rgb(LINE)).justify_between().children(
            [("Cut", Inspector::Cut), ("Brief", Inspector::Brief), ("Versions", Inspector::Versions)]
                .into_iter()
                .map(|(name, tab)| {
                    button(cx, name, Inspect(tab), true)
                        .h(px(28.))
                        .when(self.inspector != tab, |d| d.bg(rgb(PANEL)).text_color(rgb(MUTED)))
                }),
        );
        let panel = match self.inspector {
            Inspector::Cut => div()
                .child(
                    row()
                        .gap_2()
                        .child(
                            label(format!("{:02}", i + 1))
                                .rounded_md()
                                .bg(rgb(LINE))
                                .px_1()
                                .py_1()
                                .flex_none(),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(e.clip_title(&t.active().file)),
                        ),
                )
                .child(self.trim_bar(e, cx))
                .child(
                    row()
                        .mt_3()
                        .pt_2()
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .justify_between()
                        .child(button(cx, "←", Change(Edit::Move(i.saturating_sub(1))), i > 0))
                        .child(button(cx, "→", Change(Edit::Move(i + 1)), i + 1 < n))
                        .child(button(cx, "Duplicate", Change(Edit::Duplicate), n < MAX_CUTS).px_1())
                        .child(button(cx, "Remove", Change(Edit::Remove), n > 1).px_1()),
                )
                .child(
                    row()
                        .mt_2()
                        .gap_2()
                        .child(button(cx, "In  I", In, true).flex_1().bg(rgb(PANEL)))
                        .child(button(cx, "Out  O", Out, true).flex_1().bg(rgb(PANEL))),
                ),
            Inspector::Brief => match &e.prompt {
                Some(prepared) => {
                    let has_t3 = !prepared.target.is_empty();
                    let send_label = if prepared.thread.is_some() { "Send revision" } else { "Send to T3" };
                    let info = if has_t3 {
                        format!("T3 project: {} · Target: {}", prepared.target, prepared.version)
                    } else {
                        "Set PEPITE_T3_PROJECT to send directly to T3.".into()
                    };
                    div()
                        .child(
                            row()
                                .gap_1p5()
                                .flex_wrap()
                                .child(button(cx, "Edit brief", Inspect(Inspector::Brief), true))
                                .child(button(cx, "Copy prompt", CopyPrompt, !self.busy()))
                                .when(has_t3, |d| {
                                    d.child(
                                        button(cx, send_label, SendT3, !e.handed_off && !self.busy())
                                            .bg(rgb(GOLD))
                                            .text_color(rgb(BG)),
                                    )
                                }),
                        )
                        .child(div().my_2().child(label(info)))
                        .child(div().text_size(px(12.)).child(prepared.prompt.clone()))
                }
                None => div()
                    .child(label("Format"))
                    .child(row().my_1().gap_1().children(
                        [("Montage", "montage"), ("Highlight", "highlight"), ("Short", "short")].map(
                            |(title, key)| {
                                let active = e.format == key;
                                button(cx, title, SetFormat(key), !self.busy())
                                    .flex_1()
                                    .h(px(26.))
                                    .when(!active, |d| d.bg(rgb(BG)).text_color(rgb(MUTED)))
                                    .when(active, |d| d.bg(rgb(0x363942)).text_color(rgb(LIGHT)))
                            },
                        ),
                    ))
                    .child(label("Editing instructions").mt_2())
                    .child(
                        div()
                            .my_2()
                            .bg(rgb(BG))
                            .min_h(px(if compact { 56. } else { 120. }))
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(GOLD))
                            .p_2()
                            .when(e.brief.is_empty(), |d| d.text_color(rgb(MUTED)))
                            .child(if e.brief.is_empty() {
                                "Type or paste a brief…".to_owned()
                            } else {
                                format!("{}▏", e.brief)
                            }),
                    )
                    .child(
                        button(
                            cx,
                            if e.dirty() { "Save and review prompt" } else { "Review prompt" },
                            ReviewPrompt,
                            !self.busy(),
                        )
                        .w_full(),
                    )
                    .child(div().mt_2().child(label("Esc to return to the cut"))),
            },
            Inspector::Versions => {
                let versions = e.project.as_ref().map_or(&[][..], |p| p.versions.as_slice());
                let history = e.project.as_ref().map_or(&[][..], |p| p.history.as_slice());
                let mut view = div()
                    .when(versions.is_empty(), |d| {
                        d.child(label("Export an MP4 or send to T3 to see renders here."))
                    })
                    .children(versions.iter().enumerate().map(|(i, file)| {
                        div().id(("version", i)).mb_3().child(div().truncate().child(file.clone())).child(
                            row()
                                .mt_1()
                                .gap_2()
                                .child(button(cx, "Open", OpenVersion(i), true))
                                .child(button(cx, "Copy path", CopyPath(i), true)),
                        )
                    }));
                if !history.is_empty() {
                    view = view
                        .child(
                            div()
                                .mt_3()
                                .pt_2()
                                .border_t_1()
                                .border_color(rgb(LINE))
                                .mb_2()
                                .child(label("Handoff history")),
                        )
                        .children(history.iter().enumerate().map(|(i, h)| {
                            let summary = if h.brief.trim().is_empty() { &h.title } else { h.brief.trim() };
                            let heading = match &h.target {
                                Some(target) if !target.is_empty() => {
                                    format!("{} ({target}) · {}", h.action, h.time)
                                }
                                _ => format!("{} · {}", h.action, h.time),
                            };
                            div()
                                .id(("history", i))
                                .mb_2()
                                .p_2()
                                .rounded_md()
                                .bg(rgb(BG))
                                .child(
                                    div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).child(heading),
                                )
                                .child(label(h.version.clone()).truncate())
                                .when(!summary.is_empty(), |d| d.child(label(summary.to_owned()).truncate()))
                        }));
                }
                view
            }
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(if compact { 224. } else { 272. }))
            .h_full()
            .bg(rgb(PANEL))
            .rounded_lg()
            .p(px(if compact { 10. } else { 14. }))
            .text_size(px(13.))
            .child(tabs)
            .child(div().id("inspector").flex_1().min_h_0().mt_3().overflow_y_scroll().child(panel))
    }

    fn viewer(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let t = &e.timeline;
        let i = t.selected();
        let frame = e.playback.as_ref().and_then(|p| p.frame.as_ref());
        let viewer = row().flex_1().min_h_0().relative().justify_center().bg(rgb(0x090a0d));
        let viewer = if let Some(err) = &e.error {
            viewer.child(label(format!("{err}. Press Play to retry.")))
        } else if let Some(f) = frame {
            viewer.child(img(f.pixels.clone()).absolute().size_full().object_fit(ObjectFit::Contain))
        } else {
            viewer.child(label("Opening montage…"))
        };
        let playing = frame.is_some_and(|f| !f.paused);
        let controls = row()
            .h(px(42.))
            .flex_none()
            .px_2()
            .child(button(cx, "◀│", Select(i.saturating_sub(1)), i > 0).bg(rgb(PANEL)))
            .child(button(cx, if playing { "Pause" } else { "Play" }, Toggle, true).w(px(52.)).bg(rgb(PANEL)))
            .child(button(cx, "│▶", Select(i + 1), i + 1 < t.cuts().len()).bg(rgb(PANEL)))
            .child(
                row()
                    .flex_1()
                    .justify_center()
                    .gap_2()
                    .text_size(px(12.))
                    .child(precise(e.position))
                    .child(label(format!("/  {}", stamp(t.duration())))),
            )
            .child(button(cx, "↶  Restart", Home, true).bg(rgb(PANEL)));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .rounded_lg()
            .overflow_hidden()
            .bg(rgb(PANEL))
            .child(viewer)
            .child(controls)
    }

    fn segment(&self, e: &Editor, i: usize) -> Div {
        let t = &e.timeline;
        let cut = &t.cuts()[i];
        let selected = t.selected() == i;
        let target = matches!(self.drag, Some(Edit::Move(to)) if to == i);
        let start = t.offset(i);
        let progress = ((e.position - start) / cut.length()).clamp(0., 1.) as f32;
        let poster = div()
            .relative()
            .size_full()
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(PANEL))
            .when_some(e.posters.get(&cut.file), |d, p| {
                d.child(img(p.clone()).absolute().size_full().object_fit(ObjectFit::Cover))
            })
            .child(div().absolute().size_full().bg(linear_gradient(
                180.,
                linear_color_stop(rgba(0x090a0d11), 0.1),
                linear_color_stop(rgba(0x090a0def), 1.),
            )))
            .child(
                div()
                    .absolute()
                    .top_2()
                    .left_2()
                    .rounded_md()
                    .px_1()
                    .py(px(2.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::MEDIUM)
                    .bg(rgba(0x090a0dbc))
                    .when(selected, |d| d.bg(rgb(GOLD)).text_color(rgb(BG)))
                    .child(format!("{:02}", i + 1)),
            )
            .child(
                row()
                    .absolute()
                    .bottom_1()
                    .left_2()
                    .right_2()
                    .gap_2()
                    .text_size(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(e.clip_title(&cut.file)),
                    )
                    .child(div().flex_none().child(stamp(cut.length()))),
            );
        div()
            .h_full()
            .flex()
            .flex_col()
            .relative()
            .flex_basis(px(0.))
            .flex_grow((cut.length() / MIN_CUT) as f32)
            .min_w(px(132.))
            .pr(px(3.))
            .child(
                row()
                    .h(px(24.))
                    .flex_none()
                    .justify_between()
                    .child(label(stamp(start)).text_size(px(11.)))
                    .when(i + 1 == t.cuts().len(), |d| {
                        d.child(label(stamp(t.duration())).text_size(px(11.)))
                    }),
            )
            .child(
                div()
                    .id(("segment", i))
                    .flex_1()
                    .min_h_0()
                    .rounded_lg()
                    .p(px(if selected || target { 2. } else { 1. }))
                    .bg(rgb(if selected || target { GOLD } else { LINE }))
                    .hover(|d| d.bg(rgb(GOLD)))
                    .child(poster),
            )
            .when(selected, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(relative(progress))
                        .top(px(19.))
                        .bottom_0()
                        .w(px(2.))
                        .bg(rgb(LIGHT))
                        .child(div().w(px(6.)).h(px(5.)).bg(rgb(LIGHT))),
                )
            })
    }

    fn strip(&self, e: &Editor, compact: bool, cx: &Context<Self>) -> Div {
        let t = &e.timeline;
        let n = t.cuts().len();
        let summary = format!("{n} {}  ·  {}", if n == 1 { "cut" } else { "cuts" }, stamp(t.duration()));
        let lane = row()
            .id("sequence")
            .h(px(if compact { 108. } else { 129. }))
            .overflow_x_scroll()
            .track_scroll(&e.scroll)
            .cursor_pointer()
            .children((0..n).map(|i| self.segment(e, i)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, ev: &MouseDownEvent, _, cx| {
                    if s.busy() {
                        return;
                    }
                    s.finish_name();
                    let e = s.editor.as_mut().unwrap();
                    let (i, at) = e.hit(ev.position.x);
                    e.seek(at);
                    s.drag = Some(Edit::Move(i));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|s, ev: &MouseMoveEvent, _, cx| {
                if let Some(Edit::Move(_)) = s.drag {
                    let (to, _) = s.editor.as_ref().unwrap().hit(ev.position.x);
                    s.drag = Some(Edit::Move(to));
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, cx| s.finish_drag(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|s, _, _, cx| s.finish_drag(cx)));
        div()
            .flex_none()
            .pt_2()
            .child(
                row()
                    .h(px(46.))
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Sequence"))
                    .child(label(summary).flex_1())
                    .child(button(cx, "+  Add clips", AddClips, n < MAX_CUTS && !self.busy())),
            )
            .child(lane)
            .child(self.status(e, cx))
    }

    fn status(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let status = row().h(px(43.)).gap_2();
        if self.busy.is_none() && self.message.is_empty() {
            return status.child(label(
                "Drag to reorder or use the arrow buttons. Trimming leaves the saved clips intact.",
            ));
        }
        status
            .child(
                div()
                    .text_size(px(13.))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.busy.unwrap_or(&self.message).to_owned()),
            )
            .when(!self.busy() && e.dirty(), |d| {
                d.child(button(cx, "Save copy", Copy, true)).child(button(cx, "Discard", Discard, true))
            })
    }
}

impl Editor {
    fn hit(&self, x: Pixels) -> (usize, f64) {
        let x = x - self.scroll.offset().x;
        let t = &self.timeline;
        for (i, cut) in t.cuts().iter().enumerate() {
            if let Some(b) = self.scroll.bounds_for_item(i)
                && x < b.right()
            {
                let fraction = ((x - b.left()) / b.size.width).clamp(0., 1.) as f64;
                return (i, t.offset(i) + fraction * cut.length());
            }
        }
        (t.cuts().len() - 1, t.duration())
    }
}

impl Render for Studio {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = w.viewport_size();
        let compact = viewport.width < px(940.) || viewport.height < px(680.);
        let page = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .text_color(rgb(LIGHT))
            .text_size(px(14.))
            .px(px(if compact { 18. } else { 30. }));
        let Some(e) = self.editor.as_ref() else {
            return page
                .items_center()
                .justify_center()
                .gap_3()
                .child(self.busy.unwrap_or(&self.message).to_owned())
                .when(!self.busy(), |d| d.child(button(cx, "Back to Library", Back, true)));
        };
        let page = page.child(self.header(e, compact, cx));
        page.child(
            row()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .gap(px(if compact { 12. } else { 16. }))
                .child(self.viewer(e, cx))
                .child(self.inspector(e, compact, cx)),
        )
        .child(self.strip(e, compact, cx))
    }
}
