mod finder;
mod recordings;
mod saved;
mod welcome;

use super::*;
use crate::{
    library::{FindField, Poster, Shelf},
    montage::MAX_CUTS,
    studio::Target,
};

const SEARCH: &str = "M18 10a8 8 0 1 1-16 0 8 8 0 0 1 16 0 M16 16l6 6";
const GRID: &str = "M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z";
const LIST: &str = "M3 4h18v16H3z M3 9h18 M14 9v11";
const FILM: &str = "M3 10h18v11H3Z M3 10 2 6 19 2l1 4Z M7 5l4 3 M13 4l4 3";

fn duration_badge(duration: f64) -> Div {
    div()
        .absolute()
        .bottom_1()
        .right_1()
        .rounded_sm()
        .px_1()
        .bg(rgba(0x000000cc))
        .text_size(px(11.))
        .text_color(rgb(LIGHT))
        .child(clock(duration.round()))
}

impl Clipper {
    pub(super) fn library_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        use Shelf::*;
        let key = ev.keystroke.key.as_str();
        let m = ev.keystroke.modifiers;
        if m.alt || ev.is_held && !self.browser.searching && !matches!(key, "up" | "down") {
            return;
        }
        if m.control && m.shift && key.eq_ignore_ascii_case("f") {
            self.shelf(Find, cx);
            self.browser.finder.focus = Some(FindField::Zone);
            cx.notify();
            return;
        }
        if self.browser.shelf == Find {
            self.finder_key(ev, cx);
            return;
        }
        if self.welcome_visible() && !m.control && !self.browser.searching {
            match key {
                "escape" if self.browser.recording_setup.is_some() => {
                    self.browser.recording_setup = None;
                    cx.notify();
                    return;
                }
                "c" => {
                    self.show_recording_setup(cx);
                    return;
                }
                "s" if self.browser.recording_setup.is_none() => return self.try_sample(cx),
                _ => {}
            }
        }
        if m.control && key == "f" {
            self.browser.searching = true;
        } else if self.browser.searching {
            let focus = !matches!(key, "enter" | "escape");
            if key == "escape" {
                self.browser.query.clear()
            }
            if focus {
                edit_text(&mut self.browser.query, Field::SingleLine(100), ev, cx);
            }
            self.browser.list = Default::default();
            self.reconcile(cx);
            self.browser.searching = focus;
        } else {
            match (m.control, key, self.browser.shelf) {
                (false, "r", _) => self.refresh(cx),
                (false, "escape", Destination) => self.shelf(Saved, cx),
                (false, "escape", _) => {
                    self.browser.query.clear();
                    self.reconcile(cx);
                }
                (true, "o", _) => {
                    if let Some(p) = self.library.projects.first() {
                        self.project(p.clone(), cx);
                    }
                }
                (true, "a", Saved) => {
                    let files = self
                        .filtered_clips()
                        .into_iter()
                        .take(MAX_CUTS)
                        .map(|i| self.library.clips[i].file.clone())
                        .collect::<Vec<_>>();
                    if self.browser.picks == files {
                        self.browser.picks.clear()
                    } else {
                        self.browser.picks = files;
                        self.measure_picks(cx);
                    }
                }
                (false, "up", Saved) => self.next_clip(-1, cx),
                (false, "down", Saved) => self.next_clip(1, cx),
                (false, "space", Saved) if !self.browser.gallery => self.play_saved(cx),
                (false, "a", Saved) if !self.browser.gallery => {
                    if let Some(p) = &self.browser.preview {
                        self.pick(&p.file.clone(), cx);
                    }
                }
                (false, "enter", Saved) if !self.browser.picks.is_empty() => self.send_picks(cx),
                (false, "enter", Recordings) => {
                    if let Some(&i) = self.filtered_recordings().first() {
                        self.open(i, None, cx)
                    }
                }
                _ => return,
            }
        }
        cx.notify();
    }

    pub(super) fn photo(&self, key: &Poster) -> Div {
        div()
            .relative()
            .flex_none()
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(0x24262c))
            .when_some(self.browser.images.get(key).and_then(Option::as_ref), |d, img_data| {
                d.child(img(img_data.clone()).absolute().size_full().object_fit(ObjectFit::Cover))
            })
    }

    fn shelves(&self, short: bool, cx: &Context<Self>) -> Div {
        use Shelf::*;
        let b = &self.browser;
        let mut tabs = row().gap_5().flex_1().min_w_0();
        if b.shelf == Destination {
            tabs = tabs
                .child(command("back-picks", "‹  Back", cx, |app, cx| app.shelf(Saved, cx)))
                .child(format!("Add {} to a project", count(b.picks.len(), "clip")));
        } else {
            for (shelf, title, n) in [
                (Saved, "Saved clips", Some(self.library.clips.len())),
                (Recordings, "Recordings", Some(self.library.recordings.len())),
                (Projects, "Projects", Some(self.library.projects.len())),
                (Find, "Find a play", b.finder.searched.then_some(b.finder.results.len())),
            ] {
                let active = b.shelf == shelf;
                tabs = tabs.child(
                    row()
                        .id(title)
                        .h(px(36.))
                        .gap_2()
                        .cursor_pointer()
                        .text_color(rgb(if active { LIGHT } else { MUTED }))
                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .when(active, |d| d.border_b_2().border_color(rgb(LIGHT)))
                        .hover(|d| d.text_color(rgb(LIGHT)))
                        .child(title)
                        .when_some(n, |d, n| {
                            d.child(
                                div()
                                    .rounded_md()
                                    .px_1p5()
                                    .text_size(px(11.))
                                    .bg(rgb(if active { 0x373a41 } else { 0x22242a }))
                                    .child(n.to_string()),
                            )
                        })
                        .on_click(cx.listener(move |app, _, _, cx| app.shelf(shelf, cx))),
                );
            }
        }
        let hint = match b.shelf {
            Saved => "Search clips",
            Recordings => "Search recordings",
            _ => "Search projects",
        };
        let input = row()
            .id("search")
            .h(px(33.))
            .w(px(if short { 184. } else { 232. }))
            .px_3()
            .gap_2()
            .border_1()
            .border_color(rgb(if b.searching { GOLD } else { LINE }))
            .bg(rgb(PANEL))
            .rounded_md()
            .cursor_text()
            .child(icon(SEARCH, 15., MUTED))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(rgb(if b.query.is_empty() && !b.searching { MUTED } else { LIGHT }))
                    .child(if b.searching {
                        format!("{}│", b.query)
                    } else if b.query.is_empty() {
                        hint.to_string()
                    } else {
                        b.query.clone()
                    }),
            )
            .when(!b.query.is_empty(), |d| {
                d.child(
                    command("clear-query", "×", cx, |app, cx| {
                        app.browser.query.clear();
                        app.browser.searching = false;
                        app.reconcile(cx);
                        cx.notify();
                    })
                    .px_1(),
                )
            })
            .on_click(cx.listener(|app, _, _, cx| {
                app.browser.searching = true;
                cx.notify()
            }));
        let mut head = row().flex_none().gap_3().h(px(if short { 52. } else { 70. })).child(tabs);
        if b.shelf != Find {
            head = head.child(input);
        }
        if matches!(b.shelf, Saved | Recordings) {
            let mut toggle =
                row().p(px(3.)).gap_1().rounded_md().border_1().border_color(rgb(LINE)).bg(rgb(PANEL));
            for (gallery, path) in [(false, LIST), (true, GRID)] {
                let active = if b.shelf == Recordings { !b.recording_list } else { b.gallery } == gallery;
                toggle = toggle.child(
                    command(("layout", gallery as usize), "", cx, move |app, cx| {
                        app.browser.pause();
                        if app.browser.shelf == Recordings {
                            app.browser.recording_list = !gallery;
                        } else {
                            app.browser.gallery = gallery;
                        }
                        app.browser.searching = false;
                        app.reconcile(cx);
                        cx.notify();
                    })
                    .px_1p5()
                    .h(px(26.))
                    .gap_0()
                    .when(active, |d| d.bg(rgb(0x373a41)))
                    .child(icon(path, 16., if active { LIGHT } else { MUTED })),
                );
            }
            head = head.child(toggle);
        }
        head
    }

    fn gallery(&self, indices: Vec<usize>, saved: bool, w: &Window, cx: &Context<Self>) -> impl IntoElement {
        let cols = if w.viewport_size().width < px(1140.) { 3 } else { 4 };
        let height = (f32::from(w.viewport_size().width) - 104.) / cols as f32 * 9. / 16.;
        uniform_list(
            "gallery",
            indices.len().div_ceil(cols),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|j| {
                        let items = &indices[j * cols..((j + 1) * cols).min(indices.len())];
                        let keys = items
                            .iter()
                            .filter_map(|&i| {
                                if saved {
                                    Some(Poster::Clip(app.library.clips[i].file.clone()))
                                } else {
                                    let r = &app.library.recordings[i];
                                    r.missing.is_none().then(|| Poster::Recording(r.part.clone(), r.first))
                                }
                            })
                            .collect::<Vec<_>>();
                        app.load_posters(keys, cx);
                        let mut cards = div().flex().gap_4().h(px(height + 86.)).w_full();
                        for &i in items {
                            cards = cards.child(if saved {
                                app.saved_row(i, height, true, cx)
                            } else {
                                app.recording_card(i, height, true, cx)
                            });
                        }
                        cards.children((items.len()..cols).map(|_| div().flex_1()))
                    })
                    .collect()
            }),
        )
        .flex_1()
        .min_h_0()
    }

    fn projects(&self, cx: &Context<Self>) -> Div {
        let adding = self.browser.shelf == Shelf::Destination;
        let mut body = div().id("projects").flex_1().min_h_0().overflow_y_scroll();
        let mut any = false;
        if let Some(title) = self.studio.read(cx).active() {
            let action = if adding { "Add to current montage" } else { "Resume in Studio" };
            body = body.child(
                row()
                    .gap_4()
                    .h(px(77.))
                    .px_4()
                    .mb_3()
                    .rounded_lg()
                    .bg(rgb(PANEL))
                    .child(icon(FILM, 21., GOLD))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(div().truncate().child(title.to_string()))
                            .child(label("Open in Studio")),
                    )
                    .child(primary(command("resume-project", action, cx, move |app, cx| {
                        if adding {
                            app.compose(Target::Active, app.browser.picks.clone(), cx)
                        } else {
                            app.navigate(Tab::Studio, cx)
                        }
                    }))),
            );
            any = true;
        }
        let query = self.browser.query.trim().to_lowercase();
        for (i, p) in self.library.projects.iter().enumerate() {
            if !p.title.to_lowercase().contains(&query) || self.studio.read(cx).editing(p) {
                continue;
            }
            let cuts = p.sequence.as_deref().map_or(p.clips.len(), |seq| seq.len());
            let kind = match p.format.as_str() {
                "short" => "Short",
                "highlight" => "Highlight",
                _ => "Montage",
            };
            let details =
                format!("{kind}  ·  {}  ·  {}", count(cuts, "cut"), count(p.versions.len(), "version"));
            let action = if adding { "Add to project" } else { "Open in Studio" };
            let project = p.clone();
            body = body.child(
                row()
                    .gap_4()
                    .h(px(76.))
                    .px_4()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(icon(FILM, 21., MUTED))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(div().font_weight(FontWeight::SEMIBOLD).truncate().child(p.title.clone()))
                            .child(label(details)),
                    )
                    .child(secondary(command(("project", i), action, cx, move |app, cx| {
                        app.project(project.clone(), cx)
                    }))),
            );
            any = true;
        }
        if !any {
            if !query.is_empty() {
                return self.no_results(cx);
            }
            return self.empty_library(
                "No projects yet",
                "Choose saved clips in playback order, then open them in Studio.",
                cx,
            );
        }
        div().flex().flex_col().flex_1().min_h_0().child(body)
    }

    fn no_results(&self, cx: &Context<Self>) -> Div {
        row().flex_1().justify_center().gap_4().child("No matches").child(secondary(command(
            "reset-search",
            "Clear search",
            cx,
            |app, cx| {
                app.browser.query.clear();
                app.browser.searching = false;
                app.reconcile(cx);
                cx.notify();
            },
        )))
    }

    pub(super) fn empty_library(&self, title: &str, detail: &str, cx: &Context<Self>) -> Div {
        let mut actions = row().gap_3();
        if !self.library.clips.is_empty() && self.tab != Tab::Clip {
            actions = actions.child(primary(command("choose-clips", "Choose saved clips", cx, |app, cx| {
                app.shelf(Shelf::Saved, cx)
            })));
        }
        if !self.library.projects.is_empty() && self.tab == Tab::Studio {
            actions = actions.child(secondary(command("projects", "Browse projects", cx, |app, cx| {
                app.shelf(Shelf::Projects, cx)
            })));
        }
        if !self.library.recordings.is_empty() {
            actions =
                actions.child(secondary(command("choose-recording", "Browse recordings", cx, |app, cx| {
                    app.shelf(Shelf::Recordings, cx)
                })));
        } else {
            actions = actions.child(primary(command("choose-file", "Import recording", cx, |app, cx| {
                app.import_recording(cx)
            })));
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .px_5()
            .child(icon(FILM, 30., GOLD))
            .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(21.)).child(title.to_owned()))
            .child(label(detail.to_owned()).text_size(px(14.)))
            .child(actions.mt_2())
    }

    pub(super) fn library_view(&mut self, w: &Window, cx: &mut Context<Self>) -> Div {
        let short = w.viewport_size().height < px(690.);
        let head = self.shelves(short, cx);
        let body = match self.browser.shelf {
            _ if self.welcome_visible() => self.welcome(cx),
            Shelf::Saved => self.saved_clips(w, cx),
            Shelf::Recordings => self.recordings(w, cx),
            Shelf::Projects | Shelf::Destination => self.projects(cx),
            Shelf::Find => self.finder_view(w, cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(if w.viewport_size().width < px(1050.) { 18. } else { 28. }))
            .pb(px(if short { 12. } else { 22. }))
            .child(head)
            .child(body)
    }
}

fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}
