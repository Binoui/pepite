#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Marks {
    #[default]
    Empty,
    In(f64),
    Range(Cut),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    start: f64,
    end: f64,
}

impl Cut {
    pub fn start(self) -> f64 {
        self.start
    }

    pub fn end(self) -> f64 {
        self.end
    }

    pub fn length(self) -> f64 {
        self.end - self.start
    }
}

impl Marks {
    pub fn start(self) -> Option<f64> {
        match self {
            Self::Empty => None,
            Self::In(t) => Some(t),
            Self::Range(cut) => Some(cut.start),
        }
    }

    pub fn cut(self) -> Option<Cut> {
        match self {
            Self::Range(cut) => Some(cut),
            _ => None,
        }
    }

    pub fn between(start: f64, end: f64) -> Self {
        if end - start >= 0.5 { Self::Range(Cut { start, end }) } else { Self::In(start) }
    }

    pub fn mark_in(self, at: f64, duration: f64) -> Self {
        let Some(old) = self.cut() else {
            return Self::In(at);
        };
        let end = if at >= old.end { at + old.length() } else { old.end };
        if end <= duration { Self::between(at, end) } else { Self::In(at) }
    }

    pub fn mark_out(self, at: f64) -> Self {
        let start = self.start().filter(|&t| t < at).unwrap_or_else(|| (at - 30.).max(0.));
        Self::between(start, at)
    }
}

#[derive(Clone, Copy)]
pub enum Drag {
    Seek,
    Start(Cut),
    End(Cut),
}

impl Drag {
    pub fn hit(marks: Marks, t: f64, tolerance: f64) -> Self {
        let Some(cut) = marks.cut() else { return Self::Seek };
        let left = (cut.start - t).abs();
        let right = (cut.end - t).abs();
        if left.min(right) > tolerance {
            Self::Seek
        } else if left < right {
            Self::Start(cut)
        } else {
            Self::End(cut)
        }
    }

    pub fn trim(self, t: f64) -> Option<Marks> {
        match self {
            Self::Start(c) => Some(Marks::Range(Cut { start: t.min(c.end - 0.5), ..c })),
            Self::End(c) => Some(Marks::Range(Cut { end: t.max(c.start + 0.5), ..c })),
            Self::Seek => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct View {
    pub start: f64,
    pub length: f64,
}

impl View {
    pub const MIN_LENGTH: f64 = 5.;

    fn bounded(start: f64, length: f64, duration: f64) -> Self {
        let length = length.min(duration);
        Self { start: start.clamp(0., duration - length), length }
    }

    pub fn around(t: f64, length: f64, duration: f64) -> Self {
        Self::bounded(t - length / 2., length, duration)
    }

    pub fn zoom_at(self, fraction: f64, factor: f64, duration: f64) -> Self {
        let fraction = fraction.clamp(0., 1.);
        let length = (self.length * factor).max(Self::MIN_LENGTH).min(duration);
        Self::bounded(self.start + fraction * (self.length - length), length, duration)
    }

    pub fn pan(self, fractions: f64, duration: f64) -> Self {
        Self::bounded(self.start + fractions * self.length, self.length, duration)
    }

    pub fn contains(self, t: f64) -> bool {
        (self.start..=self.start + self.length).contains(&t)
    }

    pub fn time(self, fraction: f64) -> f64 {
        self.start + fraction.clamp(0., 1.) * self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_preserves_part_time_and_clamps_at_the_edges() {
        let v = View::around(599., 60., 600.);
        assert_eq!(v.time(0.), 540.);
        assert_eq!(v.time(0.5), 570.);
        assert_eq!(v.time(1.1), 600.);
        assert_eq!(View::around(1., 60., 600.).time(-1.), 0.);
    }

    #[test]
    fn wheel_zoom_keeps_the_pointer_time_and_stops_at_five_seconds_or_the_full_recording() {
        let full = View { start: 0., length: 24. };
        let zoom = full.zoom_at(0.75, 0.5, 24.);
        assert_eq!(zoom.length, 12.);
        assert_eq!(zoom.time(0.75), 18.);
        let closest = zoom.zoom_at(0.75, 0.1, 24.);
        assert_eq!(closest.length, 5.);
        assert_eq!(closest.time(0.75), 18.);
        let all = closest.zoom_at(0.75, 10., 24.);
        assert_eq!((all.start, all.length), (0., 24.));
        let short = View { start: 0., length: 3. }.zoom_at(0.5, 0.5, 3.);
        assert_eq!((short.start, short.length), (0., 3.));
    }

    #[test]
    fn pan_moves_by_a_fraction_of_the_visible_span_and_stops_at_both_ends() {
        let view = View::around(12., 8., 24.);
        assert_eq!(view.pan(0.25, 24.).start, 10.);
        let left = view.pan(-2., 24.);
        let right = view.pan(2., 24.);
        assert_eq!((left.time(0.), left.time(1.)), (0., 8.));
        assert_eq!((right.time(0.), right.time(1.)), (16., 24.));
    }

    #[test]
    fn drag_nearest_edge_without_crossing_the_other() {
        let m = Marks::between(3., 4.);
        assert_eq!(Drag::hit(m, 3.4, 1.).trim(8.), Some(Marks::between(3.5, 4.)));
        assert_eq!(Drag::hit(m, 3.7, 1.).trim(1.), Some(Marks::between(3., 3.5)));
        assert_eq!(Drag::hit(m, 10., 1.).trim(0.), None);
    }

    #[test]
    fn move_a_cut_past_its_end_only_if_it_fits() {
        let marks = Marks::between(3., 12.);
        assert_eq!(marks.mark_in(15., 24.), Marks::between(15., 24.));
        assert_eq!(marks.mark_in(16., 24.), Marks::In(16.));
        assert_eq!(marks.mark_in(7., 24.), Marks::between(7., 12.));
    }

    #[test]
    fn never_preview_or_export_a_short_or_inverted_range() {
        assert_eq!(Marks::In(1.).mark_out(1.49).cut(), None);
        assert_eq!(Marks::In(1.).mark_out(1.5).cut().unwrap().length(), 0.5);
        assert_eq!(Marks::In(10.).mark_out(6.), Marks::between(0., 6.));
        assert_eq!(Marks::Empty.mark_out(65.), Marks::between(35., 65.));
    }
}
