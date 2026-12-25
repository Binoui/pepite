use super::*;
use crate::desk::Clip;

#[derive(Clone)]
struct Slot(usize, String);

impl Render for Slot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().rounded_md().py_2().px_3().bg(rgb(HOVER)).text_color(rgb(GOLD)).child(self.1.clone())
    }
}

impl Clipper {
    fn clip_source(&self, clip: &Clip) -> String {
        let part = clip.source();
        if let Some(recording) = self.library.recordings.iter().find(|r| r.part == part) {
            return recording.place.clone().unwrap_or_else(|| {
                if recording.imported { recording.title.clone() } else { recording.game.clone() }
            });
        }
        if clip.game.is_empty() { "Saved MP4".into() } else { clip.game.to_uppercase() }
    }

    fn pick_button(&self, index: usize, cx: &Context<Self>) -> Stateful<Div> {
        let clip = &self.library.clips[index];
        let n = self.browser.order(&clip.file);
        let file = clip.file.clone();
        let d = command(
            ("pick", index),
            n.map_or_else(|| "+".into(), |n| (n + 1).to_string()),
            cx,
            move |app, cx| app.pick(&file, cx),
        )
        .size(px(30.))
        .px_0();
        if n.is_some() { primary(d) } else { secondary(d).text_size(px(18.)).text_color(rgb(MUTED)) }
    }

    pub(super) fn saved_row(&self, i: usize, height: f32, gallery: bool, cx: &Context<Self>) -> Div {
        let clip = &self.library.clips[i];
        let cover =
            self.photo(&Poster::Clip(clip.file.clone())).child(duration_badge(self.browser.length(clip)));
        let title = div()
            .flex_1()
            .min_w_0()
            .child(div().font_weight(FontWeight::MEDIUM).truncate().child(clip.title()))
            .child(label(self.clip_source(clip)).truncate());
        let target = div()
            .id(("preview", i))
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, _, cx| app.watch(i, cx)));
        if gallery {
            return div()
                .flex_1()
                .min_w_0()
                .child(target.child(cover.w_full().h(px(height))))
                .child(row().mt_2().gap_2().child(title).child(self.pick_button(i, cx)));
        }
        let on = self.browser.watching(clip);
        div().h(px(height)).pb_1().w_full().child(
            row()
                .size_full()
                .rounded_lg()
                .pl_2()
                .pr_3()
                .gap_3()
                .when(on, |d| d.bg(rgb(0x272930)).border_1().border_color(rgb(0x42454e)))
                .when(!on, |d| d.hover(|d| d.bg(rgb(PANEL))))
                .child(
                    target
                        .flex()
                        .items_center()
                        .gap_3()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(cover.h(px(height - 16.)).w(px((height - 16.) * 16. / 9.)))
                        .child(title),
                )
                .child(self.pick_button(i, cx)),
        )
    }

    fn review_player(&self, i: usize, prev: bool, next: bool, short: bool, cx: &Context<Self>) -> Div {
        let clip = &self.library.clips[i];
        let preview = self.browser.preview.as_ref().unwrap();
        let frame = preview.frame.as_ref();
        let playing = frame.is_some_and(|f| !f.paused);
        let dur = preview.length(clip);
        let position = preview.position();
        let screen = row()
            .relative()
            .id("play-screen")
            .flex_1()
            .min_h_0()
            .justify_center()
            .w_full()
            .bg(rgb(0x070709))
            .cursor_pointer()
            .on_click(cx.listener(|app, _, _, cx| app.play_saved(cx)));
        let screen = if let Some(error) = &preview.error {
            screen.child(label(format!("Cannot play clip. {error} Click to retry.")).px_4())
        } else if let Some(f) = frame {
            screen.child(img(f.pixels.clone()).absolute().size_full().object_fit(ObjectFit::Contain))
        } else {
            screen.child(label("Opening clip…"))
        };
        let track = self.browser.ruler.clone();
        let ticks = clip.ticks().filter(|t| (0. ..=dur).contains(t)).collect::<Vec<_>>();
        let progress = canvas(
            move |area, _, _| track.set(area),
            move |area, _, w, _| {
                let y = area.center().y;
                let done = area.size.width * (position / dur).clamp(0., 1.) as f32;
                for (width, ink) in [(area.size.width, 0x44464e), (done, GOLD)] {
                    w.paint_quad(
                        fill(Bounds::new(point(area.left(), y - px(2.)), size(width, px(4.))), rgb(ink))
                            .corner_radii(px(2.)),
                    );
                }
                for t in ticks {
                    let x = area.left() + area.size.width * (t / dur) as f32;
                    w.paint_quad(fill(Bounds::new(point(x, y - px(4.)), size(px(1.), px(8.))), rgb(LIGHT)));
                }
                w.paint_quad(
                    fill(
                        Bounds::new(point(area.left() + done - px(5.), y - px(5.)), size(px(10.), px(10.))),
                        rgb(GOLD),
                    )
                    .corner_radii(px(5.)),
                );
            },
        )
        .size_full();
        let controls = row()
            .h(px(if short { 35. } else { 46. }))
            .flex_none()
            .gap_1()
            .pl_2()
            .pr_4()
            .child(
                command("prev-clip", "", cx, |app, cx| app.next_clip(-1, cx))
                    .px_2()
                    .gap_0()
                    .child(icon("M5 5v14 M19 5 8 12l11 7z", 16., if prev { LIGHT } else { MUTED }))
                    .when(!prev, |d| d.opacity(0.35)),
            )
            .child(command("play-clip", "", cx, |app, cx| app.play_saved(cx)).px_2().gap_0().child(icon(
                if playing { "M8 5v14 M16 5v14" } else { "M6 4v16l13-8z" },
                18.,
                LIGHT,
            )))
            .child(
                command("next-clip", "", cx, |app, cx| app.next_clip(1, cx))
                    .px_2()
                    .gap_0()
                    .child(icon("M19 5v14 M5 5l11 7-11 7z", 16., if next { LIGHT } else { MUTED }))
                    .when(!next, |d| d.opacity(0.35)),
            )
            .child(label(clock(position)).ml_2().text_color(rgb(LIGHT)))
            .child(div().flex_1().h_full().mx_3().cursor_pointer().child(progress).on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, ev: &MouseDownEvent, _, cx| {
                    app.browser.scrubbing = true;
                    app.scrub_saved(ev.position.x, cx);
                }),
            ))
            .child(label(clock(dur.round())));
        let file = clip.file.clone();
        let order = self.browser.order(&file);
        let pick = command(
            "add-preview",
            order.map_or_else(|| "+   Add to montage".to_string(), |n| format!("✓   Added  ·  {:02}", n + 1)),
            cx,
            move |app, cx| app.pick(&file, cx),
        )
        .h(px(37.))
        .px_4();
        let pick = if order.is_some() {
            pick.bg(rgb(0x342c1c)).text_color(rgb(GOLD)).border_1().border_color(rgb(0x67512a))
        } else if self.browser.picks.is_empty() {
            primary(pick)
        } else {
            secondary(pick)
        };
        let source = clip.source();
        let info = row()
            .gap_3()
            .flex_none()
            .mt(px(if short { 7. } else { 14. }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(if short { 17. } else { 21. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(clip.title()),
                    )
                    .child(
                        row().gap_2().child(label(self.clip_source(clip)).min_w_0().truncate()).when_some(
                            self.library.recordings.iter().find(|r| r.part == source),
                            |d, r| {
                                let action = if r.missing.is_some() { "Relink source" } else { "Reopen cut" };
                                d.child(label("·")).child(
                                    command("reopen", action, cx, move |app, cx| app.reopen(i, cx))
                                        .h(px(22.))
                                        .px_1()
                                        .text_size(px(12.))
                                        .text_color(rgb(MUTED)),
                                )
                            },
                        ),
                    ),
            )
            .child(pick);
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .rounded_lg()
                    .overflow_hidden()
                    .bg(rgb(PANEL))
                    .child(screen)
                    .child(controls),
            )
            .child(info)
    }

    fn order_slot(&self, n: usize, clip: &Clip, short: bool, cx: &Context<Self>) -> Div {
        let file = clip.file.clone();
        let show = file.clone();
        let size = if short { 142. } else { 174. };
        let border = self
            .photo(&Poster::Clip(file.clone()))
            .w_full()
            .h_full()
            .child(duration_badge(self.browser.length(clip)))
            .child(
                div()
                    .absolute()
                    .left_1()
                    .top_1()
                    .px_1()
                    .bg(rgb(GOLD))
                    .text_color(rgb(BG))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .rounded_sm()
                    .child(format!("{:02}", n + 1)),
            );
        let poster = div()
            .id(("slot", n))
            .relative()
            .w_full()
            .h(px(if short { 52. } else { 84. }))
            .cursor_grab()
            .child(border)
            .on_drag(Slot(n, clip.title()), |slot, _, _, cx| cx.new(|_| slot.clone()))
            .on_drop(cx.listener(move |app, slot: &Slot, _, cx| {
                app.browser.reorder(slot.0, n);
                cx.notify();
            }))
            .on_click(cx.listener(move |app, _, _, cx| {
                if let Some(i) = app.library.clips.iter().position(|c| c.file == show) {
                    app.browser.query.clear();
                    app.watch(i, cx);
                }
            }));
        let arrow = |delta: isize, name: &'static str| {
            let to = n.saturating_add_signed(delta);
            command((name, n), name, cx, move |app, cx| {
                app.browser.reorder(n, to);
                cx.notify();
            })
            .w(px(23.))
            .h(px(23.))
            .px_0()
            .text_size(px(17.))
            .when(to == n || to >= self.browser.picks.len(), |d| d.opacity(0.3))
        };
        div()
            .flex_none()
            .w(px(size))
            .child(
                div().relative().child(poster).child(
                    command(("remove", n), "×", cx, move |app, cx| app.pick(&file, cx))
                        .absolute()
                        .top_1()
                        .right_1()
                        .size(px(22.))
                        .px_0()
                        .bg(rgba(0x141519df))
                        .text_size(px(16.)),
                ),
            )
            .child(
                row()
                    .mt_1()
                    .gap_1()
                    .child(arrow(-1, "‹"))
                    .child(div().flex_1().truncate().text_center().text_size(px(12.)).child(clip.title()))
                    .child(arrow(1, "›")),
            )
    }

    fn builder(&self, short: bool, cx: &Context<Self>) -> Div {
        let picks = &self.browser.picks;
        let clips = picks
            .iter()
            .filter_map(|file| self.library.clips.iter().find(|c| &c.file == file))
            .collect::<Vec<_>>();
        let mut title = row()
            .gap_2()
            .child(icon(FILM, 17., LIGHT))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child("Montage"));
        let hint = if picks.is_empty() {
            "Use + to add clips in playback order.".to_owned()
        } else {
            title = title.child(
                command("clear", "Clear", cx, |app, cx| {
                    app.browser.picks.clear();
                    cx.notify()
                })
                .px_1()
                .h(px(20.))
                .text_size(px(12.))
                .text_color(rgb(MUTED)),
            );
            let duration = clips.iter().map(|c| self.browser.length(c)).sum::<f64>();
            format!("{} · {}", count(picks.len(), "clip"), clock(duration.round()))
        };
        let mut top =
            row().gap_2().child(div().flex_1().min_w_0().child(title).child(label(hint).truncate()));
        let action =
            if self.browser.extending { "Add to current montage  →" } else { "Open in Studio  →" };
        if !picks.is_empty() {
            if !self.library.projects.is_empty() || self.studio.read(cx).active().is_some() {
                top = top.child(
                    secondary(command("append", "Add to project", cx, |app, cx| {
                        app.shelf(Shelf::Destination, cx)
                    }))
                    .h(px(36.)),
                );
            }
            top = top.child(
                primary(command("create", action, cx, |app, cx| app.send_picks(cx))).h(px(36.)).px_4(),
            );
        } else {
            top = top.child(
                row()
                    .h(px(36.))
                    .px_4()
                    .rounded_md()
                    .bg(rgb(HOVER))
                    .text_color(rgb(MUTED))
                    .text_size(px(13.))
                    .child(action),
            );
        }
        let body = div()
            .flex_none()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(LINE))
            .rounded_xl()
            .px_4()
            .py(px(if short { 8. } else { 13. }))
            .mt(px(if short { 10. } else { 18. }))
            .child(top);
        if clips.is_empty() {
            return body;
        }
        body.child(
            row()
                .id("storyboard")
                .mt(px(if short { 6. } else { 12. }))
                .gap_3()
                .overflow_x_scroll()
                .track_scroll(&self.browser.strip)
                .children(clips.into_iter().enumerate().map(|(i, clip)| self.order_slot(i, clip, short, cx))),
        )
    }

    pub(super) fn saved_clips(&mut self, w: &Window, cx: &mut Context<Self>) -> Div {
        let short = w.viewport_size().height < px(690.);
        let indices = self.filtered_clips();
        let posters = self.browser.picks.iter().map(|f| Poster::Clip(f.clone())).collect::<Vec<_>>();
        self.load_posters(posters, cx);
        let mut body = div().flex_1().min_h_0().flex().flex_col();
        if self.library.clips.is_empty() {
            return self.empty_library(
                "No saved clips yet",
                "Open a recording in Clip to save your first play.",
                cx,
            );
        }
        if indices.is_empty() {
            body = body.child(self.no_results(cx));
        } else if self.browser.gallery {
            body = body.child(self.gallery(indices, true, w, cx));
        } else if let Some(pos) = indices.iter().position(|&i| self.browser.watching(&self.library.clips[i]))
        {
            let height = if short {
                56.
            } else if self.browser.picks.is_empty() {
                84.
            } else {
                72.
            };
            let player = self.review_player(indices[pos], pos > 0, pos + 1 < indices.len(), short, cx);
            let rows = uniform_list(
                "saved-clips",
                indices.len(),
                cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                    let items = &indices[range];
                    let keys = items
                        .iter()
                        .map(|&i| Poster::Clip(app.library.clips[i].file.clone()))
                        .collect::<Vec<_>>();
                    app.load_posters(keys, cx);
                    items.iter().map(|&i| app.saved_row(i, height, false, cx)).collect()
                }),
            )
            .w(relative(0.37))
            .h_full()
            .track_scroll(&self.browser.list);
            body = body.child(row().flex_1().min_h_0().gap_5().child(player).child(rows));
        }
        body.child(self.builder(short, cx))
    }
}
