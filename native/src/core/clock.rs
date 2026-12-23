use super::time_util::round_n;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub session_start: f64,
    pub session_end: f64,
    pub wall_delta: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clock {
    pub start: f64,
    pub offset: f64,
    pub steps: Vec<Step>,
}

impl Clock {
    pub fn new(start: f64, offset: f64, steps: Vec<Step>) -> Self {
        Self { start, offset, steps }
    }

    pub fn simple(start: f64) -> Self {
        Self { start, offset: 0.0, steps: Vec::new() }
    }

    pub fn with_offset(&self, offset: f64) -> Self {
        Self { start: self.start, offset, steps: self.steps.clone() }
    }

    pub fn session(&self, part_t: f64) -> f64 {
        self.offset + part_t
    }

    pub fn of_session(&self, session_t: f64) -> f64 {
        session_t - self.offset
    }

    pub fn wall(&self, part_t: f64) -> f64 {
        if self.steps.is_empty() {
            return self.start + self.offset + part_t;
        }
        let t = self.session(part_t);
        let mut shift = 0.0;
        for step in &self.steps {
            if t <= step.session_start {
                break;
            }
            if t < step.session_end {
                shift += step.wall_delta * (t - step.session_start) / (step.session_end - step.session_start);
                break;
            }
            shift += step.wall_delta;
        }
        round_n(self.start + (t + shift), 6)
    }

    pub fn of_wall(&self, wall: f64) -> f64 {
        let mut t = wall - self.start;
        for step in &self.steps {
            if t <= step.session_start {
                break;
            }
            if t < step.session_end + step.wall_delta {
                let span = step.session_end - step.session_start + step.wall_delta;
                t -= step.wall_delta * (t - step.session_start) / span;
                break;
            }
            t -= step.wall_delta;
        }
        self.of_session(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_step_inverts_wall_and_session_times() {
        let clock =
            Clock::new(1000.0, 10.0, vec![Step { session_start: 18.0, session_end: 24.0, wall_delta: 0.6 }]);
        for part_t in [0.0, 5.0, 8.0, 11.0, 14.0, 20.0] {
            let wall = clock.wall(part_t);
            assert!((clock.of_wall(wall) - part_t).abs() < 1e-5, "part_t={part_t} wall={wall}");
        }
        assert!((clock.wall(20.0) - 1030.6).abs() < 1e-6);
    }
}
