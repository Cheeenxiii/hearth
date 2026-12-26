//! The touch screen of a console, touched by a finger or by a stylus that the
//! right stick of the first player's controller moves
//! (`protocols/engine-input.md`).
//!
//! Points are in parts of the console's touch screen, from 0 to 1 across its
//! width and height.

use std::time::Duration;

use crate::input::{Button, Pad, Position, Stick};

/// A point of the touch screen.
pub type Point = (f64, f64);

/// How far the right stick is pushed, in parts of its travel, before the
/// stylus moves.
const DEAD_ZONE: f64 = 0.2;
/// How fast a stick pushed to its end moves the stylus, in heights of the
/// screen per second (chosen, not measured).
const SPEED: f64 = 1.2;
/// How long a stylus that neither moves nor touches stays on the screen
/// (chosen, not measured).
const STAY: Duration = Duration::from_secs(3);

/// The stylus as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub at: Point,
    pub touches: bool,
}

/// What touches the screen.
#[derive(Debug)]
pub struct TouchScreen {
    /// Where the screen is touched, or was last.
    at: Point,
    /// The finger that touches it: the first one down, until it lifts. The
    /// console feels one at a time.
    finger: Option<i32>,
    /// A finger landed since the last frame of the game: a tap shorter than
    /// a frame is still one the game sees.
    landed: bool,
    stylus: Option<Stylus>,
}

impl TouchScreen {
    pub fn new(stylus: Option<Stylus>) -> TouchScreen {
        TouchScreen {
            at: (0.5, 0.5),
            finger: None,
            landed: false,
            stylus,
        }
    }

    /// The finger `id` landed on the screen.
    pub fn down(&mut self, id: i32, at: Point) {
        if self.finger.is_none() {
            self.finger = Some(id);
            self.landed = true;
            self.at = on_screen(at);
            if let Some(stylus) = &mut self.stylus {
                stylus.put_away();
            }
        }
    }

    /// The finger `id` moved. One that slides off the screen stays at its
    /// edge.
    pub fn motion(&mut self, id: i32, at: Point) {
        if self.finger == Some(id) {
            self.at = on_screen(at);
        }
    }

    pub fn up(&mut self, id: i32) {
        if self.finger == Some(id) {
            self.finger = None;
        }
    }

    /// The compositor took every touch back: the game never sees a tap that
    /// was meant for what it shows instead.
    pub fn cancel(&mut self) {
        self.finger = None;
        self.landed = false;
    }

    /// Moves the stylus by the state of `pad`, for a frame of the game that
    /// lasts `period`. A finger on the screen leaves the stylus aside.
    pub fn move_stylus(&mut self, pad: &Pad, period: Duration) {
        let Some(stylus) = &mut self.stylus else {
            return;
        };
        let presses = stylus.presses(pad);
        if self.finger.is_none() {
            stylus.advance(pad, presses, period);
            if stylus.touches {
                self.at = stylus.at;
            }
        }
    }

    /// The game ran a frame, and saw the screen as it was.
    pub fn frame_passed(&mut self) {
        self.landed = false;
    }

    /// Where the screen is touched, or was last, and whether it is.
    pub fn state(&self) -> (Point, bool) {
        let touched = self.finger.is_some()
            || self.landed
            || self.stylus.as_ref().is_some_and(|stylus| stylus.touches);
        (self.at, touched)
    }

    /// Whether the first player has a stylus.
    pub fn has_stylus(&self) -> bool {
        self.stylus.is_some()
    }

    /// Whether the right stick moves the stylus, and nothing in the game.
    pub fn takes_stick(&self) -> bool {
        self.stylus
            .as_ref()
            .is_some_and(|stylus| !stylus.shares_stick || stylus.is_out())
    }

    /// The stylus, while it is out.
    pub fn mark(&self) -> Option<Mark> {
        self.stylus
            .as_ref()
            .filter(|stylus| stylus.is_out())
            .map(|stylus| Mark {
                at: stylus.at,
                touches: stylus.touches,
            })
    }
}

/// A stylus moved with the right stick. It touches the screen while its
/// button is held.
///
/// It comes out when the stick moves it or its button is pressed, at the
/// place it was last, and goes away when it is not used for a while. The press
/// that brings it out does not touch: the player has not seen where. For a
/// console with a stick of its own there, pushing the stick does not bring it
/// out: the button does, or a click of the stick, which also puts it away. The
/// game has the stick while the stylus is away.
#[derive(Debug)]
pub struct Stylus {
    button: Position,
    shares_stick: bool,
    /// The screen's width in heights.
    aspect: f64,
    at: Point,
    /// How long it stays out without being used.
    stays: Duration,
    held: bool,
    clicked: bool,
    touches: bool,
}

/// What the first player presses in a frame.
#[derive(Clone, Copy, Debug)]
struct Presses {
    /// The button of the stylus.
    button: bool,
    /// The stick, where the console has one of its own there.
    click: bool,
}

impl Stylus {
    /// The button of the stick that moves the stylus.
    const CLICK: Position = Position::R3;

    /// The buttons that the stylus keeps for itself, of which the core hears
    /// nothing.
    pub fn buttons(button: Position, shares_stick: bool) -> impl Iterator<Item = Button> {
        [button]
            .into_iter()
            .chain(shares_stick.then_some(Self::CLICK))
            .map(Button::unused)
    }

    pub fn new(button: Position, shares_stick: bool, aspect: f32) -> Stylus {
        Stylus {
            button,
            shares_stick,
            aspect: f64::from(aspect),
            at: (0.5, 0.5),
            stays: Duration::ZERO,
            held: false,
            clicked: false,
            touches: false,
        }
    }

    fn is_out(&self) -> bool {
        !self.stays.is_zero()
    }

    fn put_away(&mut self) {
        self.stays = Duration::ZERO;
        self.touches = false;
    }

    /// What `pad` presses since the last frame.
    fn presses(&mut self, pad: &Pad) -> Presses {
        let was_held = std::mem::replace(&mut self.held, pad.holds(self.button));
        let clicked = self.shares_stick && pad.holds(Self::CLICK);
        let was_clicked = std::mem::replace(&mut self.clicked, clicked);
        Presses {
            button: self.held && !was_held,
            click: clicked && !was_clicked,
        }
    }

    fn advance(&mut self, pad: &Pad, presses: Presses, period: Duration) {
        let was_out = self.is_out();
        if presses.click && was_out {
            self.put_away();
            return;
        }
        let velocity = velocity(pad.right).filter(|_| was_out || !self.shares_stick);
        // A button held since before the stylus went away does not bring it back.
        let brought_out = presses.click || presses.button;
        if brought_out || was_out && self.held || velocity.is_some() {
            self.stays = STAY;
        } else {
            self.stays = self.stays.saturating_sub(period);
        }
        self.touches = self.held && (self.touches || was_out && presses.button);
        if let Some((x, y)) = velocity {
            let step = SPEED * period.as_secs_f64();
            self.at = on_screen((self.at.0 + x * step / self.aspect, self.at.1 + y * step));
        }
    }
}

fn on_screen((x, y): Point) -> Point {
    (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
}

/// How fast `stick` moves the stylus, in parts of its top speed, or `None` in
/// the dead zone. It grows with the square of the push, for small movements to
/// be precise.
fn velocity(stick: Stick) -> Option<(f64, f64)> {
    let part = |position: i16| f64::from(position) / f64::from(i16::MAX);
    let (x, y) = (part(stick.x), part(stick.y));
    let push = x.hypot(y);
    if push < DEAD_ZONE {
        return None;
    }
    let speed = ((push.min(1.0) - DEAD_ZONE) / (1.0 - DEAD_ZONE)).powi(2);
    Some((x / push * speed, y / push * speed))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(16);
    const CENTRE: Stick = Stick { x: 0, y: 0 };
    const RIGHT: Stick = Stick { x: i16::MAX, y: 0 };

    fn button() -> Position {
        "r2".parse().unwrap_or_else(|error| panic!("{error}"))
    }

    fn screen(shares_stick: bool) -> TouchScreen {
        TouchScreen::new(Some(Stylus::new(button(), shares_stick, 4.0 / 3.0)))
    }

    fn pad(right: Stick, held: bool) -> Pad {
        Pad {
            right,
            held: if held { button().mask() } else { 0 },
            ..Pad::default()
        }
    }

    #[test]
    fn a_finger_touches_until_it_lifts() {
        let mut screen = TouchScreen::new(None);
        assert!(!screen.state().1);
        screen.down(4, (0.25, 0.75));
        screen.frame_passed();
        assert_eq!(screen.state(), ((0.25, 0.75), true));
        screen.motion(4, (0.5, 1.5));
        assert_eq!(screen.state(), ((0.5, 1.0), true));
        screen.up(4);
        assert_eq!(screen.state(), ((0.5, 1.0), false));
    }

    #[test]
    fn a_tap_shorter_than_a_frame_is_seen_for_one() {
        let mut screen = TouchScreen::new(None);
        screen.down(0, (0.5, 0.5));
        screen.up(0);
        assert!(screen.state().1);
        screen.frame_passed();
        assert!(!screen.state().1);
    }

    #[test]
    fn only_the_first_finger_counts() {
        let mut screen = TouchScreen::new(None);
        screen.down(0, (0.1, 0.1));
        screen.down(1, (0.9, 0.9));
        screen.motion(1, (0.8, 0.8));
        screen.frame_passed();
        assert_eq!(screen.state(), ((0.1, 0.1), true));
        screen.up(0);
        assert!(!screen.state().1, "the second does not take over");
    }

    #[test]
    fn a_touch_taken_back_is_not_a_tap() {
        let mut screen = TouchScreen::new(None);
        screen.down(0, (0.1, 0.1));
        screen.cancel();
        assert!(!screen.state().1);
    }

    #[test]
    fn the_stick_brings_the_stylus_out_and_the_button_touches() {
        let mut screen = screen(false);
        assert!(screen.takes_stick());
        screen.move_stylus(&pad(CENTRE, false), FRAME);
        assert_eq!(screen.mark(), None);
        screen.move_stylus(&pad(RIGHT, false), FRAME);
        let moved = screen.mark().map(|mark| mark.at.0);
        assert!(moved.is_some_and(|x| x > 0.5 && x < 0.6), "{moved:?}");
        assert!(!screen.state().1);
        screen.move_stylus(&pad(CENTRE, true), FRAME);
        assert!(screen.state().1);
        assert_eq!(Some(screen.state().0.0), moved);
        screen.move_stylus(&pad(CENTRE, false), FRAME);
        assert!(!screen.state().1);
    }

    #[test]
    fn the_press_that_brings_the_stylus_out_does_not_touch() {
        for shares_stick in [false, true] {
            let mut screen = screen(shares_stick);
            for _ in 0..3 {
                screen.move_stylus(&pad(CENTRE, true), FRAME);
                assert!(screen.mark().is_some() && !screen.state().1);
            }
            screen.move_stylus(&pad(CENTRE, false), FRAME);
            screen.move_stylus(&pad(CENTRE, true), FRAME);
            assert!(screen.state().1);
        }
    }

    #[test]
    fn an_unused_stylus_goes_away_and_a_touching_one_stays() {
        let mut screen = screen(false);
        screen.move_stylus(&pad(RIGHT, false), FRAME);
        screen.move_stylus(&pad(CENTRE, true), STAY * 2);
        assert!(screen.mark().is_some());
        screen.move_stylus(&pad(CENTRE, false), STAY / 2);
        assert!(screen.mark().is_some());
        screen.move_stylus(&pad(CENTRE, false), STAY / 2);
        assert_eq!(screen.mark(), None);
    }

    #[test]
    fn a_shared_stick_is_the_games_while_the_stylus_is_away() {
        let mut screen = screen(true);
        screen.move_stylus(&pad(RIGHT, false), FRAME);
        assert_eq!(screen.mark(), None);
        assert!(!screen.takes_stick());
        screen.move_stylus(&pad(CENTRE, true), FRAME);
        assert!(screen.takes_stick());
        screen.move_stylus(&pad(RIGHT, false), FRAME);
        assert!(screen.mark().is_some_and(|mark| mark.at.0 > 0.5));
        screen.move_stylus(&pad(CENTRE, false), STAY);
        assert!(!screen.takes_stick());
    }

    #[test]
    fn a_click_of_a_shared_stick_takes_the_stylus_out_and_puts_it_away() {
        let click = |right| Pad {
            right,
            held: Stylus::CLICK.mask(),
            ..Pad::default()
        };
        let mut screen = screen(true);
        for _ in 0..3 {
            screen.move_stylus(&click(CENTRE), FRAME);
            assert!(screen.takes_stick() && !screen.state().1);
        }
        screen.move_stylus(&pad(CENTRE, false), FRAME);
        screen.move_stylus(&pad(CENTRE, true), FRAME);
        assert!(screen.state().1);

        let both = Pad {
            held: button().mask() | Stylus::CLICK.mask(),
            ..click(RIGHT)
        };
        screen.move_stylus(&both, FRAME);
        assert!(!screen.takes_stick() && !screen.state().1);
        screen.move_stylus(&pad(RIGHT, true), FRAME);
        assert!(!screen.takes_stick(), "the held button brings nothing back");
        screen.move_stylus(&pad(RIGHT, false), FRAME);
        assert!(!screen.takes_stick(), "the push is the game's");
    }

    #[test]
    fn a_click_means_nothing_to_a_stick_of_the_stylus_alone() {
        let mut screen = screen(false);
        screen.move_stylus(&pad(RIGHT, false), FRAME);
        let click = Pad {
            held: Stylus::CLICK.mask(),
            ..Pad::default()
        };
        screen.move_stylus(&click, FRAME);
        assert!(screen.mark().is_some());
    }

    #[test]
    fn a_finger_puts_the_stylus_away() {
        let mut screen = screen(false);
        screen.move_stylus(&pad(RIGHT, false), FRAME);
        screen.down(0, (0.1, 0.1));
        screen.move_stylus(&pad(RIGHT, true), FRAME);
        assert_eq!(screen.mark(), None);
        assert_eq!(screen.state(), ((0.1, 0.1), true));
    }

    #[test]
    fn a_button_pressed_under_a_finger_does_not_bring_the_stylus_out() {
        let mut screen = screen(true);
        screen.down(0, (0.1, 0.1));
        let both = Pad {
            held: button().mask() | Stylus::CLICK.mask(),
            ..Pad::default()
        };
        screen.move_stylus(&both, FRAME);
        screen.up(0);
        screen.move_stylus(&both, FRAME);
        assert_eq!(screen.mark(), None);
        screen.move_stylus(&pad(CENTRE, false), FRAME);
        screen.move_stylus(&pad(CENTRE, true), FRAME);
        assert!(screen.mark().is_some());
    }

    #[test]
    fn the_stylus_stays_on_the_screen_and_is_as_fast_across_as_down() {
        let mut screen = screen(false);
        let corner = Stick {
            x: i16::MAX,
            y: i16::MAX,
        };
        screen.move_stylus(&pad(RIGHT, false), Duration::from_millis(100));
        let across = screen.mark().map_or(0.0, |mark| mark.at.0) - 0.5;
        assert!((across * 4.0 / 3.0 - 0.12).abs() < 1e-3, "{across}");
        for _ in 0..200 {
            screen.move_stylus(&pad(corner, false), FRAME);
        }
        assert_eq!(screen.mark().map(|mark| mark.at), Some((1.0, 1.0)));
    }

    #[test]
    fn a_stick_that_does_not_rest_at_its_centre_moves_nothing() {
        let resting = Stick { x: 5000, y: -3000 };
        assert_eq!(velocity(resting), None);
        assert_eq!(velocity(RIGHT), Some((1.0, 0.0)));
    }
}
