//! Where the sticks were pushed.

use hearth_shell_client::Axis;

/// How far a stick goes to count as pushed, and stays from the other axis.
const PUSHED: f64 = 0.8;
const ASIDE: f64 = 0.5;
/// How far a stick goes to count as moved, though not to a side.
const MOVED: f64 = 0.3;

/// The turn asked for: up, then clockwise. A stick whose axes are swapped or
/// reversed goes another way.
const TURN: [&str; 4] = ["up", "right", "down", "left"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stick {
    Left,
    Right,
}

#[derive(Debug, Default, Clone, PartialEq)]
struct Course {
    /// Where it is.
    x: f64,
    y: f64,
    /// Whether it was away from the middle when the control was asked for, and
    /// has not been let go since: that is no answer.
    held: bool,
    moved: bool,
    /// The sides that it was pushed to, in their order.
    sides: Vec<&'static str>,
}

impl Course {
    fn follow(&mut self) {
        let (x, y) = (self.x, self.y);
        if self.held {
            self.held = self.away();
            return;
        }
        let moving = MOVED..PUSHED;
        self.moved |= moving.contains(&x.abs()) || moving.contains(&y.abs());
        let ways = [(-y, x), (x, y), (y, x), (-x, y)];
        for (side, (toward, across)) in TURN.into_iter().zip(ways) {
            if toward >= PUSHED && across.abs() <= ASIDE && !self.sides.contains(&side) {
                self.sides.push(side);
            }
        }
    }

    fn away(&self) -> bool {
        self.x.abs().max(self.y.abs()) >= MOVED
    }
}

/// Both sticks since the last control was asked for.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Sticks([Course; 2]);

impl Sticks {
    /// Follows a stick, and returns which one; none for a trigger.
    pub fn follow(&mut self, axis: Axis, value: f64) -> Option<Stick> {
        let stick = match axis {
            Axis::LeftX | Axis::LeftY => Stick::Left,
            Axis::RightX | Axis::RightY => Stick::Right,
            _ => return None,
        };
        let course = &mut self.0[stick as usize];
        if matches!(axis, Axis::LeftX | Axis::RightX) {
            course.x = value;
        } else {
            course.y = value;
        }
        course.follow();
        Some(stick)
    }

    /// Whether it went all the way around, as asked or not; none before.
    pub fn turned(&self, stick: Stick) -> Option<bool> {
        let sides = &self.0[stick as usize].sides;
        (sides.len() == TURN.len()).then(|| *sides == TURN)
    }

    pub fn moved(&self, stick: Stick) -> bool {
        let course = &self.0[stick as usize];
        course.moved || !course.sides.is_empty()
    }

    /// Whether it was never let go.
    pub fn held(&self, stick: Stick) -> bool {
        self.0[stick as usize].held
    }

    /// The names of the sides it was pushed to, in their order.
    pub fn sides(&self, stick: Stick) -> &[&'static str] {
        &self.0[stick as usize].sides
    }

    /// Forgets the moves, not where the sticks are: only changes are told.
    pub fn start_again(&mut self) {
        for course in &mut self.0 {
            course.held = course.away();
            course.moved = false;
            course.sides.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Goes around from the top, the way given, and back to the middle.
    fn turn(sticks: &mut Sticks, wired: impl Fn(f64, f64) -> (f64, f64)) {
        for step in 0..=40 {
            let angle = f64::from(step) * std::f64::consts::TAU / 40.0;
            let far = if step == 40 { 0.0 } else { 1.0 };
            let (x, y) = wired(angle.sin() * far, -angle.cos() * far);
            sticks.follow(Axis::LeftX, x);
            sticks.follow(Axis::LeftY, y);
        }
    }

    #[test]
    fn a_stick_wired_as_it_should_be_turns_as_asked_and_no_other_does() {
        type Wiring = fn(f64, f64) -> (f64, f64);
        let wirings: [(Wiring, bool); 5] = [
            (|x, y| (x, y), true),
            (|x, y| (-x, y), false),
            (|x, y| (x, -y), false),
            (|x, y| (y, x), false),
            (|x, y| (-y, x), false),
        ];
        for (wired, right) in wirings {
            let mut sticks = Sticks::default();
            turn(&mut sticks, wired);
            assert_eq!(sticks.turned(Stick::Left), Some(right));
        }
    }

    #[test]
    fn a_stick_that_comes_back_has_not_moved() {
        let mut sticks = Sticks::default();
        sticks.follow(Axis::LeftX, -1.0);
        sticks.follow(Axis::LeftY, 0.0);
        sticks.start_again();
        for x in [-0.9, -0.5, -0.1] {
            assert!(sticks.held(Stick::Left));
            sticks.follow(Axis::LeftX, x);
        }
        assert!(!sticks.held(Stick::Left) && !sticks.moved(Stick::Left));
        sticks.follow(Axis::LeftX, -0.5);
        assert!(sticks.moved(Stick::Left));
    }

    #[test]
    fn a_stick_with_a_dead_axis_moves_without_turning() {
        let mut sticks = Sticks::default();
        for x in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            sticks.follow(Axis::RightX, x);
        }
        assert!(sticks.moved(Stick::Right) && sticks.turned(Stick::Right).is_none());
        assert_eq!(sticks.sides(Stick::Right), ["left", "right"]);
        assert!(!sticks.moved(Stick::Left));
    }

    #[test]
    fn a_stick_that_stops_short_moves_and_reaches_no_side() {
        let mut sticks = Sticks::default();
        for axis in [Axis::LeftX, Axis::LeftY] {
            sticks.follow(axis, 0.75);
            sticks.follow(axis, 0.0);
        }
        assert!(sticks.moved(Stick::Left));
        assert!(sticks.sides(Stick::Left).is_empty());
    }
}
