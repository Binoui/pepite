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

#[derive(Clone, Copy)]
pub struct View {
    pub start: f64,
    pub length: f64,
}

impl View {
    pub fn around(t: f64, duration: f64) -> Self {
        let length = duration.min(60.);
        Self { start: (t - length / 2.).clamp(0., duration - length), length }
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
        let v = View::around(599., 600.);
        assert_eq!(v.time(0.), 540.);
        assert_eq!(v.time(0.5), 570.);
        assert_eq!(v.time(1.1), 600.);
        assert_eq!(View::around(1., 600.).time(-1.), 0.);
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
