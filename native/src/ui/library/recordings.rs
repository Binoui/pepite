use super::*;

impl Clipper {
    pub(super) fn filtered_recordings(&self) -> Vec<usize> {
        let query = self.browser.query.trim().to_lowercase();
        self.library
            .recordings
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                (r.title.to_lowercase().contains(&query)
                    || r.game.to_lowercase().contains(&query)
                    || r.place.as_ref().is_some_and(|p| p.to_lowercase().contains(&query)))
                .then_some(i)
            })
            .collect()
    }

    pub(super) fn recording_card(&self, i: usize, height: f32, gallery: bool, cx: &Context<Self>) -> Div {
        let r = &self.library.recordings[i];
        let resumed = self.parked.contains_key(&r.part)
            || self.current.as_ref().is_some_and(|open| open.recording.part == r.part);
        let missing = r.missing.is_some();
        let relink = || {
            let part = r.part.clone();
            primary(command(("relink", i), "Relink", cx, move |app, cx| {
                app.relink_recording(part.clone(), cx)
            }))
        };
        let mut cover = if missing {
            row()
                .relative()
                .justify_center()
                .rounded_md()
                .bg(rgb(0x24262c))
                .when(gallery, |d| d.child(relink()))
                .when(!gallery, |d| d.child(icon(FILM, 22., MUTED)))
        } else {
            self.photo(&Poster::Recording(r.part.clone(), r.first)).child(duration_badge(r.duration))
        }
        .h(px(height));
        let status = if missing {
            Some("Missing")
        } else if r.live {
            Some("LIVE")
        } else if r.imported {
            Some("Imported")
        } else if r.kept {
            Some("Kept")
        } else {
            None
        };
        if let Some(tag) = status {
            cover = cover.child(
                div()
                    .absolute()
                    .top_1()
                    .left_1()
                    .bg(rgba(0x16171bdf))
                    .rounded_sm()
                    .text_size(px(11.))
                    .px_1()
                    .text_color(rgb(if r.live { 0xff8888 } else { LIGHT }))
                    .child(tag),
            );
        }
        let mut title = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(r.place.clone().unwrap_or_else(|| r.label())),
            )
            .child(
                label(if missing {
                    let name = r.part.name();
                    format!(
                        "Imported {}  {}  ·  {}",
                        &name[..10],
                        name[11..19].replace('-', ":"),
                        &name[20..26]
                    )
                } else if r.place.is_some() {
                    format!("{}  ·  {}", r.label(), r.game)
                } else {
                    r.game.clone()
                })
                .truncate(),
            );
        if resumed && !missing {
            title = title.child(label("Continue in Clip").text_color(rgb(GOLD)));
        }
        let open = div().id(("open-part", i)).when(r.duration > 0., |d| {
            d.cursor_pointer()
                .hover(|d| d.text_color(rgb(GOLD)))
                .on_click(cx.listener(move |app, _, _, cx| app.open(i, None, cx)))
        });
        if gallery {
            return div().flex_1().min_w_0().child(open.child(cover.w_full()).child(title.mt_2()));
        }
        div().h(px(height + 16.)).child(
            row()
                .size_full()
                .gap_3()
                .pr_2()
                .rounded_md()
                .hover(|d| d.bg(rgb(PANEL)))
                .child(
                    open.flex()
                        .flex_1()
                        .min_w_0()
                        .gap_4()
                        .items_center()
                        .child(cover.w(px(height * 16. / 9.)))
                        .child(title),
                )
                .when(r.imported, |d| {
                    let name = r.part.name().to_owned();
                    d.child(
                        command(("remove-import", i), "Remove", cx, move |app, cx| {
                            app.remove_import(name.clone(), cx)
                        })
                        .text_color(rgb(0xff9d98)),
                    )
                })
                .when(r.kept, |d| {
                    let name = r.part.name().to_owned();
                    d.child(
                        command(("unkeep", i), "Unkeep", cx, move |app, cx| app.unkeep(name.clone(), cx))
                            .text_color(rgb(MUTED)),
                    )
                })
                .when(missing, |d| d.child(relink()))
                .when(r.duration >= 0.5, |d| {
                    d.child(
                        command(("last", i), "Last 30s", cx, move |app, cx| app.last_seconds(i, cx))
                            .text_color(rgb(MUTED)),
                    )
                })
                .when(r.duration > 0., |d| {
                    d.child(secondary(command(("open", i), "Open in Clip", cx, move |app, cx| {
                        app.open(i, None, cx)
                    })))
                }),
        )
    }

    fn latest_recording(&self, compact: bool, cx: &Context<Self>) -> Div {
        let r = &self.library.recordings[0];
        let draft = self
            .current
            .as_ref()
            .filter(|open| open.recording.part == r.part)
            .map(|open| &open.draft)
            .or_else(|| self.parked.get(&r.part));
        let moments = self.browser.latest.as_ref().map_or(&[][..], |latest| latest.game.moments.as_slice());
        let status = if let Some(cut) = draft.and_then(|d| d.marks.cut()) {
            format!("Cut started at {}   ·   {} selected", clock(cut.start()), precise(cut.length()))
        } else if r.imported && !r.synced() {
            "Imported recording   ·   No log".into()
        } else {
            let tags = moments.iter().filter(|m| m.kind == "tag").count();
            format!("{}   ·   {}", count(moments.len(), "moment"), count(tags, "tag"))
        };
        let open = if draft.is_some() { "Continue in Clip" } else { "Open in Clip" };
        let title = r.place.clone().unwrap_or_else(|| r.label());
        let heading = if r.live {
            "LIVE"
        } else if r.place.is_some() {
            &r.title
        } else {
            "Latest recording"
        };
        let caption = format!("{heading}    ·    {}    ·    {}", clock(r.duration), r.game);
        let panel = div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .justify_end()
            .bg(linear_gradient(
                65.,
                linear_color_stop(rgba(0x03050afe), 0.),
                linear_color_stop(rgba(0x05070c18), 1.),
            ))
            .p(px(if compact { 16. } else { 26. }))
            .child(div().text_size(px(13.)).truncate().child(caption))
            .child(
                div()
                    .my_1()
                    .text_size(px(if compact { 24. } else { 30. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(title),
            )
            .child(div().text_size(px(13.)).child(status))
            .child(
                row()
                    .mt_4()
                    .gap_3()
                    .child(primary(command("open-latest", open, cx, |app, cx| app.open(0, None, cx))))
                    .child(secondary(command("latest-cut", "Last 30s", cx, |app, cx| {
                        app.last_seconds(0, cx)
                    }))),
            );
        let shot =
            self.photo(&Poster::Recording(r.part.clone(), r.first)).h_full().flex_1().min_w_0().child(panel);
        let mut feature = row().h(px(if compact { 196. } else { 278. })).flex_none().gap_4().child(shot);
        if !moments.is_empty() {
            let mut list = div()
                .w(relative(0.35))
                .h_full()
                .rounded_md()
                .bg(rgb(PANEL))
                .px_4()
                .py(px(if compact { 6. } else { 14. }))
                .flex()
                .flex_col()
                .child(
                    row()
                        .justify_between()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child("Latest moments"))
                        .child(
                            command("all-moments", "View all  ›", cx, |app, cx| app.open(0, None, cx))
                                .text_color(rgb(MUTED)),
                        ),
                );
            for (i, event) in moments.iter().enumerate().rev().take(3) {
                list = list.child(
                    row()
                        .id(("recent", i))
                        .flex_1()
                        .gap_2()
                        .px_1()
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgb(HOVER)))
                        .child(div().size(px(7.)).flex_none().rounded_full().bg(rgb(color(&event.kind))))
                        .child(div().flex_1().min_w_0().truncate().child(event.text.clone()))
                        .child(label(clock(event.t)))
                        .on_click(cx.listener(move |app, _, _, cx| app.recent_moment(i, cx))),
                );
            }
            feature = feature.child(list);
        }
        feature
    }

    pub(super) fn recordings(&self, w: &Window, cx: &Context<Self>) -> Div {
        let mut indices = self.filtered_recordings();
        if self.library.recordings.is_empty() {
            return self.empty_library("No recordings yet", "Drop an MP4 or MKV here, or choose Import.", cx);
        }
        if indices.is_empty() {
            return self.no_results(cx);
        }
        let mut body = div().flex().flex_col().flex_1().min_h_0();
        if !self.browser.recording_list {
            if self.browser.query.is_empty() && self.library.recordings[0].duration >= 0.5 {
                indices.remove(0);
                let compact = w.viewport_size().height < px(690.);
                body = body.child(self.latest_recording(compact, cx));
                if indices.is_empty() {
                    return body;
                }
                body = body.child(
                    row()
                        .flex_none()
                        .h(px(if compact { 40. } else { 58. }))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Earlier recordings"),
                );
            }
            return body.child(self.gallery(indices, false, w, cx));
        }
        body.child(
            uniform_list(
                "recordings",
                indices.len(),
                cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                    let items = &indices[range];
                    let keys = items
                        .iter()
                        .filter_map(|&i| {
                            let r = &app.library.recordings[i];
                            r.missing.is_none().then(|| Poster::Recording(r.part.clone(), r.first))
                        })
                        .collect::<Vec<_>>();
                    app.load_posters(keys, cx);
                    items.iter().map(|&i| app.recording_card(i, 82., false, cx)).collect()
                }),
            )
            .flex_1(),
        )
    }
}
