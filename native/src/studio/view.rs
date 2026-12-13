use super::*;
use crate::{
    montage::MIN_CUT,
    ui::{BG, GOLD, HOVER, LIGHT, LINE, PANEL, label, precise, row},
};
use StudioAction::*;

fn button(cx: &Context<Studio>, name: &'static str, action: StudioAction, enabled: bool) -> Stateful<Div> {
    let primary = matches!(action, Create | Export);
    row()
        .id(name)
        .h(px(32.))
        .px_3()
        .flex_none()
        .rounded_md()
        .bg(rgb(if primary { GOLD } else { HOVER }))
        .text_color(rgb(if primary { BG } else { LIGHT }))
        .font_weight(FontWeight::MEDIUM)
        .child(name)
        .when(!enabled, |d| d.opacity(0.38))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(move |d| d.bg(rgb(if primary { 0xffcd70 } else { 0x40434b })))
                .on_click(cx.listener(move |s, _, w, cx| s.act(action, w, cx)))
        })
}

fn heading(name: &'static str, count: usize) -> Div {
    row()
        .gap_3()
        .h(px(48.))
        .flex_none()
        .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).child(name))
        .child(label(count.to_string()))
}

fn count_label(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn filename(file: &str) -> String {
    let stem = file.trim_end_matches(".mp4");
    if let Some((date, name)) = stem.split_once('_') {
        format!("{}   ·   {date}", name.replace('-', " "))
    } else {
        stem.to_owned()
    }
}

impl Studio {
    fn key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let m = ev.keystroke.modifiers;
        if m.platform {
            return;
        }
        if m.control && matches!(key, "w" | "q") {
            if self.can_close(cx) {
                w.remove_window()
            }
            return;
        }
        if let Some(title) = &mut self.rename {
            match key {
                "escape" => self.rename = None,
                "enter" => self.finish_name(),
                "backspace" => {
                    title.pop();
                }
                "a" if m.control => title.clear(),
                "v" if m.control => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        title.extend(
                            text.chars()
                                .filter(|c| !c.is_control())
                                .take(200 - title.chars().count().min(200)),
                        )
                    }
                }
                _ if !m.control && !m.alt && title.chars().count() < 200 => {
                    if key == "space" {
                        title.push(' ')
                    } else if let Some(ch) = &ev.keystroke.key_char {
                        title.push_str(ch)
                    }
                }
                _ => {}
            }
            cx.notify();
            return;
        }
        let selected = self.editor.as_ref().map_or(0, |e| e.timeline.selected());
        let action = match (m.control, m.alt, key) {
            (true, false, "a") => All,
            (true, false, "o") => Open(0),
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
            (false, false, "r") => Refresh,
            (false, false, "f2") => Rename,
            (false, false, "delete" | "backspace") => Change(Edit::Remove),
            (false, false, "enter") => Create,
            (false, false, "escape") => Back,
            _ => return,
        };
        if !ev.is_held || matches!(action, Step(_)) {
            self.act(action, w, cx)
        }
    }

    fn poster(&self, file: &str, width: f32) -> Div {
        div()
            .flex_none()
            .w(px(width))
            .h(px(width * 9. / 16.))
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(BG))
            .when_some(self.posters.get(file).and_then(Option::as_ref), |d, p| {
                d.child(img(p.clone()).size_full().object_fit(ObjectFit::Cover))
            })
    }

    fn clip_row(&self, i: usize, cx: &Context<Self>) -> Div {
        let clip = &self.clips[i];
        let order = self.picks.iter().position(|f| f == &clip.file);
        let mut info = format!("{}    ·    {:.1} s marked", clip.game.to_uppercase(), clip.end - clip.start);
        if let Some(n) = clip.event_count()
            && n > 0
        {
            info.push_str(&format!("    ·    {}", count_label(n, "event")))
        }
        if !clip.note.is_empty() {
            info.push_str(&format!("    ·    {}", clip.note))
        }
        div().pb_2().child(
            row()
                .id(("pick", i))
                .w_full()
                .h(px(86.))
                .p_2()
                .gap_3()
                .rounded_lg()
                .border_1()
                .border_color(rgb(if order.is_some() { GOLD } else { LINE }))
                .bg(rgb(if order.is_some() { 0x302a20 } else { PANEL }))
                .cursor_pointer()
                .hover(|d| d.border_color(rgb(GOLD)))
                .child(self.poster(&clip.file, 120.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().truncate().font_weight(FontWeight::MEDIUM).child(filename(&clip.file)))
                        .child(label(info).truncate()),
                )
                .child(
                    row()
                        .size(px(26.))
                        .flex_none()
                        .justify_center()
                        .rounded_full()
                        .when_some(order, |d, n| {
                            d.bg(rgb(GOLD)).text_color(rgb(BG)).child((n + 1).to_string())
                        })
                        .when(order.is_none(), |d| d.bg(rgb(HOVER)).child("+")),
                )
                .mr_1()
                .on_click(cx.listener(move |s, _, w, cx| s.act(Pick(i), w, cx))),
        )
    }

    fn catalog(&self, cx: &mut Context<Self>) -> Div {
        let count = self.picks.len();
        let full = count == self.clips.len().min(MAX_CUTS);
        let clips = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(row().justify_between().mb_2().child(heading("Saved clips", self.clips.len())).child(
                button(
                    cx,
                    if full {
                        "Clear selection"
                    } else if self.clips.len() > MAX_CUTS {
                        "Select first 50"
                    } else {
                        "Select all"
                    },
                    All,
                    !self.clips.is_empty(),
                ),
            ))
            .when(self.clips.is_empty(), |d| d.child(label("Export a clip in Clipper to start a montage.")))
            .child(
                uniform_list(
                    "clip-list",
                    self.clips.len(),
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                        s.load_posters(range.clone(), cx);
                        range.map(|i| s.clip_row(i, cx)).collect()
                    }),
                )
                .flex_1(),
            );
        let projects = div()
            .flex()
            .flex_col()
            .w(px(300.))
            .h_full()
            .gap_2()
            .child(heading("Montages", self.projects.len()))
            .when(self.projects.is_empty(), |d| d.child(label("Your saved montages will appear here.")))
            .child(div().id("project-list").flex_1().overflow_y_scroll().children(
                self.projects.iter().enumerate().map(|(i, p)| {
                    let n = p.sequence.as_ref().map_or(p.clips.len(), Vec::len);
                    div()
                        .id(("open", i))
                        .p_3()
                        .mb_2()
                        .bg(rgb(PANEL))
                        .rounded_lg()
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(HOVER)))
                        .child(div().truncate().font_weight(FontWeight::MEDIUM).child(p.title.clone()))
                        .child(
                            label(format!(
                                "{}    ·    {}",
                                count_label(n, "cut"),
                                count_label(p.versions.len(), "export")
                            ))
                            .mt_1(),
                        )
                        .on_click(cx.listener(move |s, _, w, cx| s.act(Open(i), w, cx)))
                }),
            ));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(row().flex_1().min_h_0().p_5().gap_5().items_stretch().child(clips).child(projects))
            .child(
                row()
                    .h(px(66.))
                    .flex_none()
                    .bg(rgb(PANEL))
                    .px_5()
                    .gap_3()
                    .child(div().flex_1().min_w_0().truncate().child(if count == 0 {
                        "Select clips in playback order".into()
                    } else {
                        format!(
                            "{count} selected    ·    {}",
                            self.picks.iter().map(|s| filename(s)).collect::<Vec<_>>().join("   ›   ")
                        )
                    }))
                    .child(button(cx, "Create montage", Create, count > 0 && self.busy.is_none())),
            )
    }
}

impl Studio {
    fn header(&self, compact: bool, cx: &Context<Self>) -> Div {
        let bar = row()
            .h(px(57.))
            .flex_none()
            .px_4()
            .gap_3()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(div().text_size(px(21.)).text_color(rgb(GOLD)).child("◆"))
            .child(div().text_size(px(18.)).font_weight(FontWeight::BOLD).child("Pépite"));
        if let Some(e) = &self.editor {
            let busy = self.busy.is_some();
            bar.child(button(cx, "‹ Library", Back, !busy))
                .child(label("Studio"))
                .child(
                    div()
                        .id("title")
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .truncate()
                        .text_color(rgb(GOLD))
                        .child(if let Some(name) = &self.rename {
                            format!("{name}│")
                        } else {
                            format!("{}  ✎", e.title)
                        })
                        .on_click(cx.listener(|s, _, w, cx| s.act(Rename, w, cx))),
                )
                .when(!compact, |d| d.child(label(if e.dirty() { "Unsaved" } else { "Saved" })))
                .when(e.project.as_ref().is_some_and(|p| !p.versions.is_empty()), |d| {
                    d.child(button(cx, "Copy latest MP4 path", CopyPath, !busy))
                })
                .child(button(cx, "Save", Save, !busy))
                .child(button(cx, "Export MP4", Export, !busy))
        } else {
            bar.child(button(cx, "‹ Clipper", Back, true))
                .child(div().flex_1().child("Library"))
                .child(button(cx, "Refresh", Refresh, self.busy.is_none()))
        }
    }

    fn scrub(&mut self, x: Pixels, start: bool, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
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
                draw(bounds.left(), 6., bounds.size.width, 18., LINE);
                draw(x(a), 6., x(b) - x(a), 18., 0x795b2c);
                draw(x(a) - px(2.), 1., px(5.), 28., GOLD);
                draw(x(b) - px(3.), 1., px(5.), 28., GOLD);
            },
        )
        .size_full();
        div()
            .px_4()
            .pb_3()
            .flex_none()
            .child(
                row()
                    .justify_between()
                    .child(label("Source trim"))
                    .child(label(format!("{}  –  {}", precise(a), precise(b))).text_color(rgb(GOLD))),
            )
            .child(
                div()
                    .h(px(30.))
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
                    .child(button(cx, "In  I", In, true))
                    .child(button(cx, "Out  O", Out, true))
                    .child(button(cx, "Reset", Change(Edit::Reset), true)),
            )
    }

    fn at(&self, x: Pixels) -> f64 {
        let b = self.track.get();
        ((x - b.left()) / b.size.width).clamp(0., 1.) as f64
            * self.editor.as_ref().unwrap().timeline.duration()
    }

    fn strip(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let t = &e.timeline;
        let duration = t.duration();
        let index = t.selected();
        let bounds = self.track.clone();
        let position = e.position;
        let mut ticks = vec![];
        let mut offset = 0.;
        let mut lane = row().size_full();
        for (i, cut) in t.cuts().iter().enumerate() {
            if let Some(clip) = self.clips.iter().find(|c| c.file == cut.file) {
                ticks.extend(
                    clip.ticks().filter(|v| (cut.start..cut.end).contains(v)).map(|v| offset + v - cut.start),
                );
            }
            offset += cut.length();
            let selected = i == index;
            lane = lane.child(
                div()
                    .w(relative((cut.length() / duration) as f32))
                    .h_full()
                    .pr(px(2.))
                    .overflow_hidden()
                    .child(
                        row()
                            .size_full()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(if selected { GOLD } else { 0x426563 }))
                            .bg(rgb(if selected { 0x694e24 } else { 0x243f40 }))
                            .px_2()
                            .gap_2()
                            .overflow_hidden()
                            .child(
                                div()
                                    .text_color(rgb(if selected { GOLD } else { 0x87d9cd }))
                                    .child(format!("{:02}", i + 1)),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(filename(&cut.file))),
                    ),
            );
        }
        let target = if let Some(Edit::Move(to)) = self.drag { Some(t.offset(to)) } else { None };
        let overlay = canvas(
            move |b, _, _| bounds.set(b),
            move |b, _, w, _| {
                let x = |at: f64| b.left() + b.size.width * (at / duration) as f32;
                for at in ticks {
                    w.paint_quad(fill(
                        Bounds::new(point(x(at), b.top() + px(4.)), size(px(3.), px(7.))),
                        rgb(GOLD),
                    ));
                }
                if let Some(at) = target {
                    w.paint_quad(fill(
                        Bounds::new(point(x(at), b.top()), size(px(4.), b.size.height)),
                        rgb(GOLD),
                    ));
                }
                w.paint_quad(fill(
                    Bounds::new(point(x(position), b.top()), size(px(2.), b.size.height)),
                    rgb(LIGHT),
                ));
                w.paint_quad(fill(
                    Bounds::new(point(x(position) - px(3.), b.top()), size(px(8.), px(5.))),
                    rgb(LIGHT),
                ));
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        div()
            .flex_none()
            .px_4()
            .pb_4()
            .child(
                row()
                    .justify_between()
                    .h(px(23.))
                    .children((0..=4).map(|i| label(precise(duration * i as f64 / 4.)))),
            )
            .child(
                div()
                    .relative()
                    .h(px(58.))
                    .child(lane)
                    .child(overlay)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, ev: &MouseDownEvent, _, cx| {
                            if s.busy.is_some() {
                                return;
                            }
                            let at = s.at(ev.position.x);
                            let e = s.editor.as_mut().unwrap();
                            e.seek(at);
                            s.drag = Some(Edit::Move(e.timeline.selected()));
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|s, ev: &MouseMoveEvent, _, cx| {
                        if let Some(Edit::Move(_)) = s.drag {
                            let to = s.editor.as_ref().unwrap().timeline.locate(s.at(ev.position.x));
                            s.drag = Some(Edit::Move(to));
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(MouseButton::Left, cx.listener(|s, _, _, cx| s.finish_drag(cx)))
                    .on_mouse_up_out(MouseButton::Left, cx.listener(|s, _, _, cx| s.finish_drag(cx))),
            )
    }

    fn workspace(&self, e: &Editor, compact: bool, cx: &mut Context<Self>) -> Div {
        let t = &e.timeline;
        let n = t.cuts().len();
        let i = t.selected();
        let frame = e.playback.as_ref().and_then(|p| p.frame.as_ref());
        let mut viewer = row().flex_1().min_h_0().relative().justify_center().bg(rgb(0x090a0d));
        viewer = if let Some(err) = &e.error {
            viewer.child(label(format!("{err}. Press Play to retry.")))
        } else if let Some(f) = frame {
            viewer.child(img(f.pixels.clone()).absolute().size_full().object_fit(ObjectFit::Contain))
        } else {
            viewer.child(label("Opening montage…"))
        };
        let controls = row()
            .h(px(54.))
            .flex_none()
            .px_3()
            .gap_2()
            .child(button(cx, "↤", Home, true))
            .child(button(cx, if frame.is_some_and(|f| !f.paused) { "Pause" } else { "Play" }, Toggle, true))
            .child(div().flex_1().child(format!("{}  /  {}", precise(e.position), precise(t.duration()))))
            .child(button(cx, "Undo", Change(Edit::Undo), t.can_undo()))
            .child(button(cx, "Redo", Change(Edit::Redo), t.can_redo()));
        let sidebar = div()
            .flex()
            .flex_col()
            .w(px(272.))
            .h_full()
            .bg(rgb(PANEL))
            .child(heading("Sequence", n).px_3())
            .child(
                uniform_list(
                    "shots",
                    n,
                    cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                        s.load_posters(range.clone(), cx);
                        let t = &s.editor.as_ref().unwrap().timeline;
                        range
                            .map(|j| {
                                let cut = &t.cuts()[j];
                                row()
                                    .id(("shot", j))
                                    .w_full()
                                    .h(px(58.))
                                    .px_3()
                                    .gap_2()
                                    .cursor_pointer()
                                    .when(j == t.selected(), |d| d.bg(rgb(0x393021)).text_color(rgb(GOLD)))
                                    .hover(|d| d.bg(rgb(HOVER)))
                                    .child(s.poster(&cut.file, 66.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(div().truncate().child(filename(&cut.file)))
                                            .child(label(format!(
                                                "{:02}   ·   {:.2} s",
                                                j + 1,
                                                cut.length()
                                            ))),
                                    )
                                    .on_click(cx.listener(move |s, _, w, cx| s.act(Select(j), w, cx)))
                            })
                            .collect()
                    }),
                )
                .track_scroll(&e.scroll)
                .flex_1(),
            )
            .child(self.trim_bar(e, cx));
        let tools = row()
            .h(px(48.))
            .px_4()
            .gap_2()
            .flex_none()
            .child(div().flex_1().child(format!("Timeline    ·    {:.2} s", t.duration())))
            .when(!compact, |d| d.child(label("Drag to reorder   ·   Space to play").mr_2()))
            .child(button(cx, "← Left", Change(Edit::Move(i.saturating_sub(1))), i > 0))
            .child(button(cx, "Right →", Change(Edit::Move(i + 1)), i + 1 < n))
            .child(button(cx, "Duplicate", Change(Edit::Duplicate), n < MAX_CUTS))
            .child(button(cx, "Remove", Change(Edit::Remove), n > 1));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(sidebar)
                    .child(div().flex().flex_col().flex_1().min_w_0().child(viewer).child(controls)),
            )
            .child(tools)
            .child(self.strip(e, cx))
    }
}

impl Render for Studio {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = w.viewport_size().width < px(1060.);
        let mut page = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG))
            .text_color(rgb(LIGHT))
            .text_size(px(14.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(self.header(compact, cx));
        if self.busy.is_some() || !self.message.is_empty() {
            let msg = self.busy.unwrap_or(&self.message);
            page = page.child(
                row()
                    .h(px(40.))
                    .flex_none()
                    .bg(rgb(0x252930))
                    .px_4()
                    .gap_2()
                    .child(div().text_color(rgb(LIGHT)).flex_1().min_w_0().truncate().child(msg.to_owned()))
                    .when(self.busy.is_none() && self.editor.as_ref().is_some_and(|e| e.dirty()), |d| {
                        d.child(button(cx, "Save copy", Copy, true))
                            .child(button(cx, "Discard", Discard, true))
                    }),
            );
        }
        let body = if let Some(e) = &self.editor { self.workspace(e, compact, cx) } else { self.catalog(cx) };
        page.child(div().flex_1().min_h_0().child(body))
    }
}
