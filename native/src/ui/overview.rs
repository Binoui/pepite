use super::{Action, Clipper, GOLD, LIGHT, LINE, MUTED, Review, clock, color, label, precise, row};
use crate::desk::{Activity, GameTimeline};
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
struct Rows {
    kills: usize,
    others: usize,
}

impl Rows {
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
    duration: f64,
    rows: Rows,
}

impl Scale {
    fn x(self, t: f64) -> Pixels {
        self.bounds.left() + self.bounds.size.width * (t / self.duration).clamp(0., 1.) as f32
    }
}

#[derive(Clone, Default)]
pub(crate) struct Overview(Rc<RefCell<Option<Plot>>>);

impl Overview {
    fn hit(&self, game: &Rc<GameTimeline>, cursor: Point<Pixels>) -> Option<Hit> {
        self.0.borrow().as_ref().filter(|p| Rc::ptr_eq(game, &p.game)).and_then(|p| p.hit(cursor))
    }
}

struct Plot {
    game: Rc<GameTimeline>,
    scale: Scale,
    markers: Vec<Marker>,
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
        for kills in [true, false] {
            let mut row: Vec<Marker> = Vec::new();
            for (i, m) in game.moments.iter().enumerate() {
                if (m.kind == "kill") != kills || m.t > scale.duration {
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
        Self { game, scale, markers }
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
        Some(Hit::Time(f64::from(fraction) * self.scale.duration))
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

fn combat_columns(samples: &[Activity], seconds: usize) -> impl Iterator<Item = Activity> {
    samples.chunks(seconds).map(|chunk| {
        chunk.iter().fold(Activity { out: 0., taken: 0. }, |peak, sample| Activity {
            out: peak.out.max(sample.out),
            taken: peak.taken.max(sample.taken),
        })
    })
}

fn paint_combat(scale: Scale, samples: &[Activity], win: &mut Window) {
    let bounds = scale.bounds;
    let baseline = bounds.top() + px(scale.rows.height() + COMBAT / 2.);
    let seconds = (scale.duration * 3. / f64::from(bounds.size.width)).ceil().max(1.) as usize;
    let peak = samples.iter().fold(1_f64, |max, a| max.max(a.out).max(a.taken));
    win.paint_quad(fill(
        Bounds::new(point(bounds.left(), baseline), size(bounds.size.width, px(1.))),
        rgb(0x414854),
    ));
    for (i, sample) in combat_columns(samples, seconds).enumerate() {
        let start = scale.x((i * seconds) as f64);
        let width = scale.x(((i + 1) * seconds) as f64) - start;
        if width <= px(0.) {
            break;
        }
        for (amount, outgoing) in [(sample.out, true), (sample.taken, false)] {
            if amount <= 0. {
                continue;
            }
            let height = px(2. + (COMBAT / 2. - 4.) * (amount / peak).sqrt() as f32);
            let (top, color) = if outgoing { (baseline - height, OUT) } else { (baseline + px(1.), TAKEN) };
            let rect = Bounds::new(point(start, top), size((width - px(1.)).max(px(1.)), height));
            win.paint_quad(fill(rect, rgb(color)).corner_radii(px(1.)));
        }
    }
}

impl Clipper {
    pub(super) fn game_overview(&self, review: &Review, window: &Window, cx: &Context<Self>) -> Div {
        let game = review.game.clone();
        let duration = review.recording.duration;
        let kills = game.moments.iter().filter(|m| m.kind == "kill").count();
        let rows = Rows { kills, others: game.moments.len() - kills };
        let activity = !game.activity.is_empty();
        let height = rows.height() + if activity { COMBAT } else { 0. };
        let overview = self.overview.clone();
        let hover = overview.hit(&game, window.mouse_position());
        let selected = review.selected;
        let detail = match hover.or(selected.map(|i| Hit::Moment(i, 1))) {
            Some(Hit::Moment(i, count)) => {
                let m = &game.moments[i];
                let more = if count > 1 { format!("    +{} nearby", count - 1) } else { String::new() };
                label(format!("{}    {}{}", precise(m.t), m.text, more)).text_color(rgb(color(&m.kind)))
            }
            Some(Hit::Time(t)) => {
                let text = if let Some(a) = game.activity.get(t as usize) {
                    format!("{}    {:.0} dealt or healed    {:.0} taken", precise(t), a.out, a.taken)
                } else {
                    precise(t)
                };
                label(text).text_color(rgb(LIGHT))
            }
            None => label(if game.moments.is_empty() {
                "Click to seek"
            } else {
                "Click a marker to play a moment"
            }),
        };
        let header = row()
            .gap_3()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Game timeline"))
            .child(label(clock(duration)))
            .child(detail.flex_1().min_w_0().text_right().truncate());
        let mut labels = div().flex().flex_col().w(px(GUTTER)).flex_none();
        let lane = |text, ink| label(text).text_color(rgb(ink)).h(px(ROW)).line_height(px(ROW));
        if rows.kills > 0 {
            labels = labels.child(lane(format!("Kills   {}", rows.kills), GOLD));
        }
        if rows.others > 0 {
            labels = labels.child(lane(format!("Events  {}", rows.others), MUTED));
        }
        if activity {
            labels =
                labels.child(lane("Dealt + heal".to_owned(), OUT)).child(lane("Taken".to_owned(), TAKEN));
        }
        let position = review.position();
        let zoom = review.zoom;
        let chart = canvas(
            |_, _, _| (),
            move |area, _, win, cx| {
                let scale = Scale { bounds: area, duration, rows };
                let mut cache = overview.0.borrow_mut();
                if cache.as_ref().is_none_or(|p| {
                    !Rc::ptr_eq(&game, &p.game) || p.scale.bounds != area || p.scale.duration != duration
                }) {
                    *cache = Some(Plot::new(game.clone(), scale, win));
                }
                let plot = cache.as_ref().unwrap();
                let x = |t| scale.x(t);
                for i in 1..4 {
                    let at = x(duration * f64::from(i) / 4.);
                    win.paint_quad(fill(
                        Bounds::new(point(at, area.top()), size(px(1.), area.size.height)),
                        rgb(LINE),
                    ));
                }
                if let Some(view) = zoom {
                    let left = x(view.start);
                    let width = (x(view.time(1.)) - left).max(px(2.));
                    let rect = Bounds::new(point(left, area.top()), size(width, area.size.height));
                    win.paint_quad(
                        fill(rect, rgba(0xb4cdff19))
                            .border_widths(px(1.))
                            .border_color(rgb(0x7889a1))
                            .corner_radii(px(3.)),
                    );
                }
                if activity {
                    paint_combat(scale, &game.activity, win);
                }
                plot.paint_markers(selected, hover, win, cx);
                if let Some(Hit::Time(t)) = hover {
                    win.paint_quad(fill(
                        Bounds::new(point(x(t), area.top()), size(px(1.), area.size.height)),
                        rgb(MUTED),
                    ));
                }
                win.paint_quad(fill(
                    Bounds::new(point(x(position) - px(1.), area.top()), size(px(2.), area.size.height)),
                    rgb(LIGHT),
                ));
            },
        )
        .size_full();
        let plot = div()
            .flex_1()
            .min_w_0()
            .h(px(height))
            .rounded_md()
            .bg(rgb(0x131519))
            .cursor_pointer()
            .on_mouse_move(cx.listener(|_, _, _, cx| cx.notify()))
            .on_mouse_exit(cx.listener(|_, _, _, cx| cx.notify()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, ev: &MouseDownEvent, _, cx| {
                    let Some(r) = &app.current else { return };
                    let Some(hit) = app.overview.hit(&r.game, ev.position) else { return };
                    app.act(
                        match hit {
                            Hit::Moment(i, _) => Action::Jump(i, false),
                            Hit::Time(t) => Action::Seek(t),
                        },
                        cx,
                    );
                }),
            )
            .child(chart);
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
            .child(row().pr_1().child(labels).child(plot))
            .child(
                row()
                    .pl(px(GUTTER))
                    .pr_1()
                    .justify_between()
                    .children((0..=4).map(|i| label(clock(i as f64 * duration / 4.)).text_size(px(11.)))),
            )
    }
}
