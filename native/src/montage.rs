use std::collections::HashMap;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

pub const MIN_CUT: f64 = 0.1;
pub const MAX_CUTS: usize = 50;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Segment {
    pub file: String,
    pub start: f64,
    pub end: f64,
}

impl Segment {
    pub fn length(&self) -> f64 {
        self.end - self.start
    }
}

#[derive(Clone, PartialEq)]
struct Sequence {
    cuts: Vec<Segment>,
    selected: usize,
}

pub struct Timeline {
    durations: HashMap<String, f64>,
    current: Sequence,
    undo: Vec<Sequence>,
    redo: Vec<Sequence>,
}

#[derive(Clone, Copy)]
pub enum Edit {
    Move(usize),
    Duplicate,
    Remove,
    TrimIn(f64),
    TrimOut(f64),
    Reset,
    Undo,
    Redo,
}

impl Timeline {
    pub fn new(cuts: Vec<Segment>, durations: HashMap<String, f64>) -> Result<Self> {
        ensure!((1..=MAX_CUTS).contains(&cuts.len()), "Select 1 to 50 clips");
        for cut in &cuts {
            let duration = durations.get(&cut.file).copied().unwrap_or_default();
            ensure!(
                cut.start >= 0. && cut.end <= duration + 0.000001 && cut.length() >= MIN_CUT - 0.000001,
                "Check the duration of {}",
                cut.file
            );
        }
        Ok(Self { durations, current: Sequence { cuts, selected: 0 }, undo: vec![], redo: vec![] })
    }

    pub fn cuts(&self) -> &[Segment] {
        &self.current.cuts
    }
    pub fn selected(&self) -> usize {
        self.current.selected
    }
    pub fn active(&self) -> &Segment {
        &self.cuts()[self.selected()]
    }
    pub fn source_length(&self) -> f64 {
        self.durations[&self.active().file]
    }
    pub fn offset(&self, index: usize) -> f64 {
        self.cuts()[..index].iter().map(Segment::length).sum()
    }
    pub fn duration(&self) -> f64 {
        self.offset(self.cuts().len())
    }
    pub fn select(&mut self, index: usize) {
        self.current.selected = index;
    }
    pub fn locate(&self, at: f64) -> usize {
        let mut end = 0.;
        self.cuts()
            .iter()
            .position(|cut| {
                end += cut.length();
                at < end
            })
            .unwrap_or(self.cuts().len() - 1)
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn append(&mut self, batch: Timeline) -> Result<()> {
        let selected = self.cuts().len();
        ensure!(selected + batch.cuts().len() <= MAX_CUTS, "A montage can have up to {MAX_CUTS} cuts.");
        for (file, length) in &batch.durations {
            ensure!(
                self.durations.get(file).is_none_or(|old| old == length),
                "The duration of {file} changed. Reopen the project before adding this clip."
            );
        }
        let mut cuts = self.cuts().to_vec();
        cuts.extend(batch.current.cuts);
        self.durations.extend(batch.durations);
        self.commit(Sequence { cuts, selected });
        Ok(())
    }

    fn commit(&mut self, next: Sequence) {
        self.redo.clear();
        self.undo.push(std::mem::replace(&mut self.current, next));
    }

    pub fn edit(&mut self, edit: Edit) -> bool {
        let i = self.selected();
        let duration = self.source_length();
        let mut next = self.current.clone();
        let cuts = &mut next.cuts;
        let seconds = |t: f64| (t * 1_000_000.).round() / 1_000_000.;
        match edit {
            Edit::Undo => {
                let Some(prev) = self.undo.pop() else { return false };
                self.redo.push(std::mem::replace(&mut self.current, prev));
                return true;
            }
            Edit::Redo => {
                let Some(new) = self.redo.pop() else { return false };
                self.undo.push(std::mem::replace(&mut self.current, new));
                return true;
            }
            Edit::Move(to) if to < cuts.len() => {
                let cut = cuts.remove(i);
                cuts.insert(to, cut);
                next.selected = to;
            }
            Edit::Duplicate if cuts.len() < MAX_CUTS => {
                cuts.insert(i + 1, cuts[i].clone());
                next.selected += 1;
            }
            Edit::Remove if cuts.len() > 1 => {
                cuts.remove(i);
                next.selected = i.min(cuts.len() - 1);
            }
            Edit::TrimIn(t) => cuts[i].start = seconds(t.max(0.).min(cuts[i].end - MIN_CUT)),
            Edit::TrimOut(t) => cuts[i].end = seconds(t.min(duration).max(cuts[i].start + MIN_CUT)),
            Edit::Reset => {
                cuts[i].start = 0.;
                cuts[i].end = duration;
            }
            _ => return false,
        }
        if next == self.current {
            return false;
        }
        self.commit(next);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn timeline() -> Timeline {
        Timeline::new(
            vec![
                Segment { file: "a".into(), start: 0., end: 4. },
                Segment { file: "b".into(), start: 1., end: 3. },
            ],
            HashMap::from([("a".into(), 4.), ("b".into(), 3.)]),
        )
        .unwrap()
    }
    #[test]
    fn append_is_one_edit_and_preserves_each_occurrence() {
        let mut t = timeline();
        t.select(1);
        t.edit(Edit::TrimOut(2.));
        let before = t.cuts().to_vec();
        let mut batch = timeline();
        batch.edit(Edit::TrimIn(2.));
        t.append(batch).unwrap();
        assert_eq!(t.selected(), 2);
        assert_eq!(t.duration(), 9.);
        assert_eq!(&t.cuts()[..2], before);
        assert_eq!(t.active().start, 2.);
        assert_eq!(t.cuts()[3].end, 3.);
        assert!(t.edit(Edit::Undo));
        assert_eq!(t.cuts(), before);
        assert_eq!(t.selected(), 1);
        assert!(t.edit(Edit::Redo));
        assert_eq!(t.selected(), 2);
        assert!(t.edit(Edit::Reset));
        assert_eq!(t.duration(), 11.);
        assert!(t.edit(Edit::Undo));
        t.append(timeline()).unwrap();
        assert!(!t.can_redo());
    }

    #[test]
    fn failed_append_preserves_the_edit_and_redo_at_the_limit() {
        let mut t = timeline();
        for _ in 2..MAX_CUTS - 2 {
            t.edit(Edit::Duplicate);
        }
        t.append(timeline()).unwrap();
        assert_eq!(t.cuts().len(), MAX_CUTS);
        t.edit(Edit::Remove);
        t.edit(Edit::Undo);
        let before = t.cuts().to_vec();
        assert!(t.append(timeline()).is_err());
        assert_eq!(t.cuts(), before);
        assert!(t.edit(Edit::Redo));
        assert_eq!(t.cuts().len(), MAX_CUTS - 1);
    }

    #[test]
    fn appended_sources_remain_trimmable_after_redo() {
        let mut t = timeline();
        let batch = Timeline::new(
            vec![Segment { file: "c".into(), start: 1., end: 3. }],
            HashMap::from([("c".into(), 5.)]),
        )
        .unwrap();
        t.append(batch).unwrap();
        t.edit(Edit::Undo);
        t.edit(Edit::Redo);
        assert!(t.edit(Edit::Reset));
        assert_eq!(t.active().length(), 5.);
    }

    #[test]
    fn move_can_cross_an_identical_duplicate() {
        let mut t = timeline();
        t.select(1);
        t.edit(Edit::Duplicate);
        assert!(t.edit(Edit::Move(1)));
        assert_eq!(t.selected(), 1);
        assert!(t.edit(Edit::Move(0)));
        assert_eq!(t.cuts()[0].file, "b");
        assert_eq!(t.cuts()[1].file, "a");
        assert!(t.edit(Edit::Undo));
        assert_eq!(t.selected(), 1);
    }

    #[test]
    fn reordering_preserves_source_ranges_and_uses_half_open_intervals() {
        let mut t = timeline();
        t.edit(Edit::Move(1));
        assert_eq!(t.offset(1), 2.);
        assert_eq!(t.locate(1.999), 0);
        assert_eq!(t.locate(2.), 1);
        assert_eq!(t.locate(6.), 1);
        assert_eq!(t.active().file, "a");
        t.edit(Edit::Undo);
        assert_eq!(t.selected(), 0);
        assert_eq!(t.offset(1), 4.);
        t.edit(Edit::Redo);
        assert_eq!(t.selected(), 1);
    }
    #[test]
    fn minimum_cut_round_trips_as_decimal_seconds() {
        let mut t = timeline();
        t.edit(Edit::TrimIn(1.3));
        t.edit(Edit::TrimOut(0.));
        assert_eq!(t.active().end, 1.4);
        t.edit(Edit::TrimIn(2.));
        assert_eq!(t.active().start, 1.3);
    }
    #[test]
    fn repeat_has_independent_trims() {
        let mut t = timeline();
        t.edit(Edit::Duplicate);
        t.edit(Edit::TrimIn(1.));
        t.edit(Edit::TrimOut(3.));
        assert_eq!(t.duration(), 8.);
        assert_eq!(t.cuts()[0].length(), 4.);
        t.edit(Edit::Undo);
        t.edit(Edit::Reset);
        assert!(!t.can_redo());
        assert_eq!(t.duration(), 10.);
        t.edit(Edit::Remove);
        t.edit(Edit::Remove);
        assert!(!t.edit(Edit::Remove));
    }
}
