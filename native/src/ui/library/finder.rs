use super::*;
use crate::{
    desk::FindAction,
    library::{FIND_PAGE_SIZE, FindField},
};

impl Clipper {
    pub(super) fn finder_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let m = ev.keystroke.modifiers;
        if m.alt {
            return;
        }
        if m.control && key == "f" {
            self.browser.finder.focus = Some(FindField::Zone);
            cx.notify();
            return;
        }
        if key == "tab" {
            let action = self.browser.finder.query.action;
            self.browser.finder.focus = Some(match self.browser.finder.focus {
                Some(field) => field.step(action, m.shift),
                None => FindField::Zone,
            });
            cx.notify();
            return;
        }
        if let Some(field) = self.browser.finder.focus {
            match key {
                "escape" => self.browser.finder.focus = None,
                "enter" => {
                    self.browser.finder.focus = None;
                    let offset = self.browser.finder.query.offset;
                    self.run_find(offset, cx);
                    return;
                }
                _ => {
                    let before = self.browser.finder.field(field).to_owned();
                    edit_text(self.browser.finder.field_mut(field), Field::SingleLine(128), ev, cx);
                    if self.browser.finder.field(field) != before {
                        self.browser.finder.invalidate();
                    }
                }
            }
            cx.notify();
            return;
        }
        match (m.control, key) {
            (false, "enter") => {
                if self.browser.finder.searched && !self.browser.finder.results.is_empty() {
                    self.open_play(0, cx);
                } else {
                    let offset = self.browser.finder.query.offset;
                    self.run_find(offset, cx);
                }
            }
            (false, "r") => self.refresh(cx),
            (false, "escape") => self.clear_find(cx),
            _ => {}
        }
    }

    fn finder_field(&self, field: FindField, action: FindAction, cx: &Context<Self>) -> Div {
        let finder = &self.browser.finder;
        let focused = finder.focus == Some(field);
        let value = finder.field(field);
        div().flex_1().min_w(px(120.)).flex().flex_col().gap_1().child(label(field.label(action))).child(
            row()
                .id(("find-field", field as usize))
                .h(px(33.))
                .px_3()
                .rounded_md()
                .bg(rgb(BG))
                .border_1()
                .border_color(rgb(if focused { GOLD } else { LINE }))
                .cursor_text()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .text_color(rgb(if value.is_empty() && !focused { MUTED } else { LIGHT }))
                        .child(if focused {
                            format!("{value}│")
                        } else if value.is_empty() {
                            field.placeholder(action).to_owned()
                        } else {
                            value.to_owned()
                        }),
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.browser.finder.focus = Some(field);
                    cx.notify();
                })),
        )
    }

    fn play_row(&self, i: usize, cx: &Context<Self>) -> Div {
        let play = &self.browser.finder.results[i];
        let recording = self.library.recordings.iter().find(|r| r.part == play.source());
        let mut details = Vec::new();
        if !play.zone.is_empty() {
            details.push(play.zone.clone());
        }
        if !play.boss.is_empty() {
            details.push(play.boss.clone());
        }
        if let Some(r) = recording {
            details.push(r.label());
        } else {
            details.push(format!("{} · Part {}", play.name, play.part + 1));
        }
        div().h(px(64.)).child(
            row()
                .id(("play-row", i))
                .size_full()
                .gap_4()
                .px_3()
                .border_b_1()
                .border_color(rgb(LINE))
                .cursor_pointer()
                .hover(|d| d.bg(rgb(PANEL)))
                .on_click(cx.listener(move |app, _, _, cx| app.open_play(i, cx)))
                .child(
                    div()
                        .w(px(68.))
                        .flex_none()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(GOLD))
                        .child(clock(play.t)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(play.reason.clone()))
                        .child(label(details.join("  ·  ")).truncate()),
                )
                .child(
                    secondary(command(("open-play", i), "Open in Clip", cx, move |app, cx| {
                        app.open_play(i, cx)
                    }))
                    .text_color(rgb(GOLD)),
                ),
        )
    }

    pub(super) fn finder_view(&self, w: &Window, cx: &Context<Self>) -> Div {
        let finder = &self.browser.finder;
        let action = finder.query.action;
        let compact = w.viewport_size().height < px(690.);
        let mut actions = row().flex_wrap().gap_1p5();
        for kind in FindAction::ALL {
            let active = kind == action;
            actions = actions.child(
                command(("find-action", kind as usize), kind.label(), cx, move |app, cx| {
                    app.set_find_action(kind, cx)
                })
                .h(px(28.))
                .px_2p5()
                .text_size(px(12.))
                .bg(rgb(if active { 0x373a41 } else { BG }))
                .border_1()
                .border_color(rgb(if active { GOLD } else { LINE }))
                .text_color(rgb(if active { LIGHT } else { MUTED })),
            );
        }

        let mut inputs = row().gap_2p5().items_end();
        for field in FindField::ALL {
            if field.visible(action) {
                inputs = inputs.child(self.finder_field(field, action, cx));
            }
        }
        let searching = finder.loading.is_some();
        let search_label = if searching {
            "Searching…"
        } else if finder.searched {
            "Search again"
        } else {
            "Find plays"
        };
        inputs = inputs
            .child(
                primary(command("run-find", search_label, cx, |app, cx| {
                    app.browser.finder.focus = None;
                    let offset = app.browser.finder.query.offset;
                    app.run_find(offset, cx);
                }))
                .h(px(33.))
                .when(searching, |d| d.opacity(0.6)),
            )
            .child(
                secondary(command("clear-find", "Clear", cx, |app, cx| app.clear_find(cx)))
                    .h(px(33.))
                    .text_color(rgb(MUTED)),
            );

        let page_num = finder.query.offset / FIND_PAGE_SIZE + 1;
        let paged = finder.query.offset > 0 || finder.more;
        let (status_text, is_error) = if let Some(err) = &finder.error {
            (err.clone(), true)
        } else if searching {
            ("Searching WoW logs…".into(), false)
        } else if finder.searched {
            if finder.results.is_empty() {
                if finder.query.offset > 0 {
                    ("No more matches. Try the previous page.".into(), false)
                } else {
                    ("No matching plays. Try fewer filters or sync a WoW log on older imports.".into(), false)
                }
            } else if paged {
                (format!("Page {page_num}  ·  {}", count(finder.results.len(), "play")), false)
            } else {
                (count(finder.results.len(), "play"), false)
            }
        } else {
            (action.hint().to_owned(), false)
        };

        let controls = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(if compact { 8. } else { 12. }))
            .p(px(if compact { 12. } else { 16. }))
            .mb_3()
            .rounded_lg()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .child(actions)
            .child(inputs)
            .child(label(status_text).text_color(rgb(if is_error { 0xff9d98 } else { MUTED })));

        let mut body = div().flex().flex_col().flex_1().min_h_0().child(controls);
        if finder.results.is_empty() {
            let prompt = if !finder.searched && !searching {
                "Choose a play type or filter above, then click Find plays or press Enter."
            } else {
                ""
            };
            body = body.child(
                div().flex_1().flex().items_center().justify_center().child(label(prompt).text_size(px(13.))),
            );
        } else {
            let total = finder.results.len();
            body = body.child(
                uniform_list(
                    "find-results",
                    total,
                    cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                        range.map(|i| app.play_row(i, cx)).collect()
                    }),
                )
                .track_scroll(&finder.list)
                .flex_1()
                .min_h_0(),
            );
        }

        if paged {
            let offset = finder.query.offset;
            body = body.child(
                row()
                    .flex_none()
                    .pt_3()
                    .justify_between()
                    .child(
                        secondary(command("find-prev", "←  Previous", cx, move |app, cx| {
                            if app.browser.finder.query.offset > 0 {
                                app.run_find(offset.saturating_sub(FIND_PAGE_SIZE), cx);
                            }
                        }))
                        .when(offset == 0 || searching, |d| d.opacity(0.42)),
                    )
                    .child(label(format!("Page {page_num}")))
                    .child(
                        secondary(command("find-next", "Next  →", cx, move |app, cx| {
                            if app.browser.finder.more {
                                app.run_find(offset + FIND_PAGE_SIZE, cx);
                            }
                        }))
                        .when(!finder.more || searching, |d| d.opacity(0.42)),
                    ),
            );
        }
        body
    }
}
