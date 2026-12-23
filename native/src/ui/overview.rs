use super::{
    Action, Clipper, GOLD, Gesture, HOVER, LIGHT, LINE, MUTED, Review, clock, color, label, precise, row,
    scroll_view,
};
use crate::{
    cut::View,
    desk::{Activity, GameTimeline},
};
use gpui::{prelude::*, *};
use std::{cell::RefCell, rc::Rc};

const ROW: f32 = 18.;
const GUTTER: f32 = 76.;
const MARKER_GAP: f32 = 11.;
const COMBAT: f32 = 36.;
const OUT: u32 = 0x54d6bd;
const TAKEN: u32 = 0xff8292;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Moment(usize, usize),
    Time(f64),
}

#[derive(Clone, Copy)]
struct Summary {
    kills: usize,
    others: usize,
    peak: f64,
}

impl Summary {
    fn height(self) -> f32 {
        ROW * (u8::from(self.kills > 0) + u8::from(self.others > 0)) as f32
    }

    fn center(self, kind: &str) -> f32 {
        if self.kills > 0 && kind != "kill" { 1.5 * ROW } else { 0.5 * ROW }
    }
}

#[derive(Clone, Copy)]
struct Scale {
    bounds: Bounds<Pixels>,
    view: View,
    rows: Summary,
}

impl Scale {
    fn x(self, t: f64) -> Pixels {
        let fraction = (t - self.view.start) / self.view.length;
        self.bounds.left() + self.bounds.size.width * fraction as f32
    }

    fn shows(self, time: f64) -> bool {
        (self.bounds.left()..=self.bounds.right()).contains(&self.x(time))
    }

    fn span(self, start: f64, end: f64) -> Option<(Pixels, Pixels)> {
        let start = start.max(self.view.start);
        let end = end.min(self.view.time(1.));
        (start < end).then(|| {
            let left = self.x(start);
            (left, self.x(end) - left)
        })
    }
}

#[derive(Default)]
pub(crate) struct Overview {
    zoom: Option<View>,
    plot: Rc<RefCell<Option<Plot>>>,
}

impl Overview {
    fn view(&self, duration: f64) -> View {
        self.zoom.unwrap_or(View { start: 0., length: duration })
    }

    fn set_view(&mut self, view: View, duration: f64) {
        self.zoom = (view.length < duration).then_some(view);
    }

    fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.plot.borrow().as_ref().map(|p| p.scale.bounds).filter(|b| b.size.width > px(0.))
    }

    fn hit(&self, review: &Review, cursor: Point<Pixels>, window: &Window) -> Option<Hit> {
        let mut cache = self.plot.borrow_mut();
        let plot = cache.as_mut()?;
        if !Rc::ptr_eq(&review.game, &plot.game) || !plot.scale.bounds.contains(&cursor) {
            return None;
        }
        let view = self.view(review.recording.duration);
        if plot.scale.view != view {
            *plot = Plot::new(review.game.clone(), Scale { view, ..plot.scale }, window);
        }
        plot.hit(cursor)
    }

    fn summary(&self, game: &Rc<GameTimeline>) -> Summary {
        if let Some(plot) = self.plot.borrow().as_ref().filter(|p| Rc::ptr_eq(game, &p.game)) {
            return plot.scale.rows;
        }
        let kills = game.moments.iter().filter(|m| m.kind == "kill").count();
        let peak = game.activity.iter().fold(1_f64, |max, a| max.max(a.out).max(a.taken));
        Summary { kills, others: game.moments.len() - kills, peak }
    }
}

struct Plot {
    game: Rc<GameTimeline>,
    scale: Scale,
    markers: Vec<Marker>,
    columns: Vec<Column>,
}

struct Marker {
    center: Point<Pixels>,
    first: usize,
    count: usize,
    last: usize,
    label: Option<ShapedLine>,
}

impl Plot {
    fn new(game: Rc<GameTimeline>, scale: Scale, win: &Window) -> Self {
        let mut markers = Vec::new();
        let first = game.moments.partition_point(|m| m.t < scale.view.start);
        let end = game.moments.partition_point(|m| scale.x(m.t) <= scale.bounds.right());
        for kills in [true, false] {
            let mut row: Vec<Marker> = Vec::new();
            for (i, m) in game.moments.iter().enumerate().take(end).skip(first) {
                if (m.kind == "kill") != kills {
                    continue;
                }
                let x = scale.x(m.t);
                if let Some(last) = row.last_mut()
                    && x - last.center.x < px(MARKER_GAP)
                {
                    last.count += 1;
                    last.last = i;
                    continue;
                }
                let center = point(x, scale.bounds.top() + px(scale.rows.center(&m.kind)));
                row.push(Marker { center, first: i, last: i, count: 1, label: None });
            }
            let mut right = scale.bounds.right();
            for marker in row.iter_mut().rev() {
                let room = right - marker.center.x - px(19.);
                right = marker.center.x;
                if room < px(14.) {
                    continue;
                }
                let m = &game.moments[marker.first];
                let text = if marker.count > 1 {
                    format!("×{}", marker.count)
                } else {
                    m.text.replace(['\n', '\r'], " ")
                };
                let mut run = win.text_style().to_run(text.len());
                run.color = rgb(color(&m.kind)).into();
                let line = win.text_system().shape_line(text.into(), px(11.), &[run], None);
                if line.width <= room {
                    marker.label = Some(line);
                }
            }
            markers.extend(row);
        }
        let columns = combat_columns(scale, &game.activity);
        Self { game, scale, markers, columns }
    }

    fn hit(&self, cursor: Point<Pixels>) -> Option<Hit> {
        let bounds = self.scale.bounds;
        if !bounds.contains(&cursor) || bounds.size.width <= px(0.) {
            return None;
        }
        let nearest = self
            .markers
            .iter()
            .filter(|m| (m.center.y - cursor.y).abs() <= px(ROW / 2.))
            .filter(|m| {
                let dx = cursor.x - m.center.x;
                dx >= -px(7.) && dx <= m.label.as_ref().map_or(px(7.), |line| line.width + px(10.))
            })
            .min_by_key(|m| (m.center.x - cursor.x).abs());
        if let Some(m) = nearest {
            return Some(Hit::Moment(m.first, m.count));
        }
        let fraction = (cursor.x - bounds.left()) / bounds.size.width;
        Some(Hit::Time(self.scale.view.time(f64::from(fraction))))
    }

    fn paint_markers(&self, selected: Option<usize>, hover: Option<Hit>, win: &mut Window, cx: &mut App) {
        for marker in &self.markers {
            let m = &self.game.moments[marker.first];
            let active = matches!(hover, Some(Hit::Moment(i,_)) if i == marker.first)
                || selected.is_some_and(|i| {
                    let event = &self.game.moments[i];
                    (marker.first..=marker.last).contains(&i) && (event.kind == "kill") == (m.kind == "kill")
                });
            let r = px(if active {
                6.5
            } else if marker.count > 1 {
                5.
            } else {
                4.
            });
            let rect = Bounds::new(marker.center - point(r, r), size(r * 2., r * 2.));
            win.paint_quad(
                fill(rect, rgb(color(&m.kind)))
                    .corner_radii(if m.kind == "death" { px(1.) } else { r })
                    .border_widths(if active { px(2.) } else { px(1.) })
                    .border_color(rgb(if active { LIGHT } else { 0x15181e })),
            );
            if let Some(line) = &marker.label {
                let origin = marker.center + point(px(9.), -px(ROW / 2.));
                let _ = line.paint(origin, px(ROW), TextAlign::Left, None, win, cx);
            }
        }
    }
}

struct Column {
    left: Pixels,
    width: Pixels,
    sample: Activity,
}

fn combat_columns(scale: Scale, samples: &[Activity]) -> Vec<Column> {
    let first = (scale.view.start as usize).min(samples.len());
    let end = (scale.view.time(1.).ceil() as usize).min(samples.len());
    let seconds = (scale.view.length * 3. / f64::from(scale.bounds.size.width)).ceil().max(1.) as usize;
    samples[..end]
        .chunks(seconds)
        .enumerate()
        .skip(first / seconds)
        .filter_map(|(i, chunk)| {
            let bucket = i * seconds;
            let start = first.max(bucket);
            let chunk = &chunk[start - bucket..];
            let (left, width) = scale.span(start as f64, (start + chunk.len()) as f64)?;
            let sample = chunk.iter().fold(Activity { out: 0., taken: 0. }, |peak, sample| Activity {
                out: peak.out.max(sample.out),
                taken: peak.taken.max(sample.taken),
            });
            (sample.out > 0. || sample.taken > 0.).then_some(Column { left, width, sample })
        })
        .collect()
}

fn paint_combat(scale: Scale, columns: &[Column], win: &mut Window) {
    let bounds = scale.bounds;
    let baseline = bounds.top() + px(scale.rows.height() + COMBAT / 2.);
    win.paint_quad(fill(
        Bounds::new(point(bounds.left(), baseline), size(bounds.size.width, px(1.))),
        rgb(0x414854),
    ));
    for column in columns {
        let sample = &column.sample;
        for (amount, outgoing) in [(sample.out, true), (sample.taken, false)] {
            if amount <= 0. {
                continue;
            }
            let height = px(2. + (COMBAT / 2. - 4.) * (amount / scale.rows.peak).sqrt() as f32);
            let (top, color) = if outgoing { (baseline - height, OUT) } else { (baseline + px(1.), TAKEN) };
            let rect = Bounds::new(
                point(column.left, top),
                size((column.width - px(1.)).max(px(1.)).min(column.width), height),
            );
            win.paint_quad(fill(rect, rgb(color)).corner_radii(px(1.)));
        }
    }
}

impl Clipper {
    pub(super) fn drag_game(
        &mut self,
        position: Point<Pixels>,
        release: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Gesture::Game { origin, down, panning }) = &mut self.drag else { return };
        let Some(review) = &self.current else { return };
        let Some(bounds) = self.overview.bounds() else { return };
        let delta = position - *down;
        if *panning || delta.magnitude() >= 4. {
            *panning = true;
            if self.overview.zoom.is_some() {
                let duration = review.recording.duration;
                let view = origin.pan(f64::from(-delta.x / bounds.size.width), duration);
                self.overview.set_view(view, duration);
                cx.notify();
            }
        } else if release && bounds.contains(&position) {
            let Some(hit) = self.overview.hit(review, *down, window) else { return };
            self.act(
                match hit {
                    Hit::Moment(i, _) => Action::Jump(i, false),
                    Hit::Time(t) => Action::Seek(t),
                },
                cx,
            );
        }
    }

    pub(super) fn game_overview(&self, review: &Review, window: &Window, cx: &Context<Self>) -> Div {
        let game = review.game.clone();
        let duration = review.recording.duration;
        let rows = self.overview.summary(&game);
        let activity = !game.activity.is_empty();
        let height = (rows.height() + if activity { COMBAT } else { 0. }).max(ROW);
        let view = self.overview.view(duration);
        let zoomed = view.length < duration;
        let hover = self.overview.hit(review, window.mouse_position(), window);
        let selected = review.selected;
        let detail = match hover.or(selected.map(|i| Hit::Moment(i, 1))) {
            Some(Hit::Moment(i, count)) => {
                let m = &game.moments[i];
                let more = if count > 1 { format!("    +{} nearby", count - 1) } else { String::new() };
                label(format!("{}    {}{}", precise(m.t), m.text, more)).text_color(rgb(color(&m.kind)))
            }
            Some(Hit::Time(t)) => {
                let zone = game.zone_at(t).map(|z| format!("    {z}")).unwrap_or_default();
                let text = if let Some(a) = game.activity.get(t as usize) {
                    format!("{}{}    {:.0} dealt or healed    {:.0} taken", precise(t), zone, a.out, a.taken)
                } else {
                    format!("{}{}", precise(t), zone)
                };
                label(text).text_color(rgb(LIGHT))
            }
            None => label(if game.moments.is_empty() {
                "Click to seek"
            } else {
                "Click a marker to play a moment"
            }),
        };
        let control = |id: &'static str, text: &'static str| {
            row()
                .id(id)
                .flex_none()
                .px_2()
                .h(px(20.))
                .rounded_md()
                .bg(rgb(HOVER))
                .hover(|d| d.bg(rgb(0x40434b)))
                .cursor_pointer()
                .text_size(px(12.))
                .child(text)
        };
        let header = row()
            .gap_3()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Game timeline"))
            .child(label(clock(duration)))
            .when(zoomed, |d| {
                d.child(control("game-full", "Show all").on_click(cx.listener(|app, _, _, cx| {
                    app.overview.zoom = None;
                    cx.notify();
                })))
            })
            .when(duration > View::MIN_LENGTH, |d| {
                let text = if zoomed { "Center on playhead" } else { "Zoom to playhead" };
                d.child(control("game-focus", text).on_click(cx.listener(|app, _, _, cx| {
                    let Some(r) = &app.current else { return };
                    let duration = r.recording.duration;
                    let span =
                        app.overview.zoom.map_or((duration / 4.).clamp(View::MIN_LENGTH, 60.), |v| v.length);
                    app.overview.set_view(View::around(r.position(), span, duration), duration);
                    cx.notify();
                })))
                .child(label("Scroll to zoom · Drag to pan"))
            })
            .child(detail.flex_1().min_w_0().text_right().truncate());
        let mut labels = div().flex().flex_col().w(px(GUTTER)).flex_none();
        let lane = |text, ink| label(text).text_color(rgb(ink)).h(px(ROW)).line_height(px(ROW));
        if rows.kills > 0 {
            labels = labels.child(lane(format!("Kills   {}", rows.kills), LIGHT));
        }
        if rows.others > 0 {
            labels = labels.child(lane(format!("Events  {}", rows.others), MUTED));
        }
        if activity {
            labels =
                labels.child(lane("Dealt + heal".to_owned(), OUT)).child(lane("Taken".to_owned(), TAKEN));
        }
        let position = review.position();
        let cut = review.draft.marks.cut();
        let trim = review.draft.zoom;
        let cache = self.overview.plot.clone();
        let chart = canvas(
            |_, _, _| (),
            move |area, _, win, cx| {
                let scale = Scale { bounds: area, view, rows };
                let mut cache = cache.borrow_mut();
                if cache.as_ref().is_none_or(|p| {
                    !Rc::ptr_eq(&game, &p.game) || p.scale.bounds != area || p.scale.view != view
                }) {
                    *cache = Some(Plot::new(game.clone(), scale, win));
                    if area.contains(&win.mouse_position()) {
                        win.request_animation_frame();
                    }
                }
                let plot = cache.as_ref().unwrap();
                for i in 1..4 {
                    let at = scale.x(view.time(f64::from(i) / 4.));
                    win.paint_quad(fill(
                        Bounds::new(point(at, area.top()), size(px(1.), area.size.height)),
                        rgb(LINE),
                    ));
                }
                if let Some(trim) = trim
                    && let Some((left, width)) = scale.span(trim.start, trim.time(1.))
                {
                    let rect =
                        Bounds::new(point(left, area.top()), size(width.max(px(2.)), area.size.height));
                    win.paint_quad(
                        fill(rect, rgba(0xb4cdff19))
                            .border_widths(Edges {
                                top: px(1.),
                                bottom: px(1.),
                                left: if scale.shows(trim.start) { px(1.) } else { px(0.) },
                                right: if scale.shows(trim.time(1.)) { px(1.) } else { px(0.) },
                            })
                            .border_color(rgb(0x7889a1)),
                    );
                }
                if activity {
                    paint_combat(scale, &plot.columns, win);
                }
                plot.paint_markers(selected, hover, win, cx);
                if let Some(cut) = cut
                    && let Some((left, width)) = scale.span(cut.start(), cut.end())
                {
                    win.paint_quad(fill(
                        Bounds::new(point(left, area.bottom() - px(3.)), size(width.max(px(2.)), px(3.))),
                        rgb(GOLD),
                    ));
                }
                if let Some(Hit::Time(t)) = hover {
                    win.paint_quad(fill(
                        Bounds::new(point(scale.x(t), area.top()), size(px(1.), area.size.height)),
                        rgb(MUTED),
                    ));
                }
                if scale.shows(position) {
                    win.paint_quad(fill(
                        Bounds::new(
                            point(scale.x(position) - px(1.), area.top()),
                            size(px(2.), area.size.height),
                        ),
                        rgb(LIGHT),
                    ));
                }
            },
        )
        .size_full();
        let plot = div()
            .h(px(height))
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(0x131519))
            .cursor_pointer()
            .when(zoomed && !matches!(hover, Some(Hit::Moment(..))), |d| d.cursor_grab())
            .on_mouse_move(cx.listener(|_, _, _, cx| cx.notify()))
            .on_mouse_exit(cx.listener(|_, _, _, cx| cx.notify()))
            .child(chart);
        let ticks = row().when(zoomed, |d| d.cursor_grab()).children((0..=4).map(|i| {
            let t = view.time(f64::from(i) / 4.);
            let text = if view.length < 60. { precise(t) } else { clock(t) };
            let tick = label(text).text_size(px(11.));
            match i {
                0 => tick.w(relative(0.125)),
                4 => tick.w(relative(0.125)).text_right(),
                _ => tick.w(relative(0.25)).text_center(),
            }
        }));
        let timeline = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .on_scroll(cx.listener(|app, ev: &ScrollEvent, window, cx| {
                if app.drag.is_some() {
                    return;
                }
                let Some(r) = &app.current else { return };
                let Some(bounds) = app.overview.bounds() else { return };
                let duration = r.recording.duration;
                let marker = match app.overview.hit(r, ev.position, window) {
                    Some(Hit::Moment(i, _)) => Some(r.game.moments[i].t),
                    _ => None,
                };
                let next = scroll_view(app.overview.view(duration), duration, bounds, ev, marker);
                app.overview.set_view(next, duration);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, ev: &MouseDownEvent, _, _| {
                    let Some(r) = &app.current else { return };
                    app.drag = Some(Gesture::Game {
                        origin: app.overview.view(r.recording.duration),
                        down: ev.position,
                        panning: false,
                    });
                }),
            )
            .child(plot)
            .child(ticks);
        div()
            .flex_none()
            .bg(rgb(0x1d2026))
            .px_4()
            .py_2()
            .flex()
            .flex_col()
            .gap_1()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(header)
            .child(row().items_start().pr_1().child(labels).child(timeline))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Activity, Bounds, COMBAT, Hit, Plot, Rc, Scale, Summary, View, combat_columns, point, px, size,
    };

    fn scale(start: f64) -> Scale {
        Scale {
            bounds: Bounds::new(point(px(100.), px(0.)), size(px(500.), px(COMBAT))),
            view: View { start, length: 5. },
            rows: Summary { kills: 0, others: 0, peak: 100. },
        }
    }

    #[test]
    fn panned_game_hits_absolute_times_and_clips_overlays() {
        let scale = scale(12.);
        let plot = Plot { game: Rc::default(), scale, markers: vec![], columns: vec![] };
        assert_eq!(plot.hit(point(px(350.), px(10.))), Some(Hit::Time(14.5)));
        assert_eq!(scale.x(14.5), px(350.));
        assert_eq!(scale.span(4., 12.), None);
        assert_eq!(scale.span(17., 20.), None);
        assert_eq!(scale.span(4., 14.5), Some((px(100.), px(250.))));
        assert_eq!(scale.span(14.5, 20.), Some((px(350.), px(250.))));
    }

    #[test]
    fn end_of_a_long_recording_is_visible_at_the_right_edge() {
        let duration = 48133.544;
        let view = View::around(duration, 7566.874, duration);
        let last = Scale { view, ..scale(0.) };
        assert!(last.shows(duration));
        assert!(!last.shows(view.start - 1.));
    }

    #[test]
    fn combat_seconds_are_clipped_at_fractional_edges() {
        let samples: Vec<_> = (0..10).map(|i| Activity { out: f64::from(i), taken: 0. }).collect();
        let bars = combat_columns(scale(2.5), &samples);
        assert_eq!(bars.len(), 6);
        assert_eq!((bars[0].sample.out, bars[0].left, bars[0].width), (2., px(100.), px(50.)));
        assert_eq!((bars[5].sample.out, bars[5].left, bars[5].width), (7., px(550.), px(50.)));
        assert!(combat_columns(scale(12.), &samples).is_empty());
    }
}
