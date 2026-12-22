//! What is in the foreground, and the transitions between foregrounds.
//!
//! The foreground is home or one game. The shell asks for a change; the
//! compositor cross-fades from the current foreground to the new one and
//! reports the change once the fade completes. A game becomes the foreground
//! only once it has mapped a toplevel, so the screen never shows a game
//! without a frame.

use std::time::{Duration, Instant};

/// Length of the cross-fade between two foregrounds.
pub const TRANSITION: Duration = Duration::from_millis(250);
/// Length of the dimming fade when an overlay appears or goes.
pub const DIM_FADE: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Foreground {
    Home,
    /// A game, by its security context instance id.
    Game(String),
}

impl Foreground {
    /// The instance id `hearth_shell_v1.foreground` reports: empty for home.
    pub fn instance_id(&self) -> &str {
        match self {
            Foreground::Home => "",
            Foreground::Game(id) => id,
        }
    }
}

#[derive(Debug)]
struct Transition {
    from: Foreground,
    started: Instant,
}

/// A level that eases from one value to another.
#[derive(Debug, Clone, Copy)]
struct Fade {
    target: f32,
    from: f32,
    started: Instant,
    /// Whether the fade has ended, as the timer that ends it reports.
    ended: bool,
}

impl Fade {
    fn new(now: Instant) -> Fade {
        Fade {
            target: 0.0,
            from: 0.0,
            started: now,
            ended: true,
        }
    }

    fn value(&self, now: Instant) -> f32 {
        if self.ended {
            return self.target;
        }
        let progress = eased_progress(self.started, now, DIM_FADE);
        self.from + (self.target - self.from) * progress
    }

    /// Starts a fade to `target` from where the value is. Returns whether
    /// a fade started: it does not when the value already heads there.
    fn set(&mut self, target: f32, now: Instant) -> bool {
        if self.target == target {
            return false;
        }
        self.from = self.value(now);
        self.target = target;
        self.started = now;
        self.ended = false;
        true
    }
}

#[derive(Debug)]
pub struct Stage {
    /// The foreground being shown, or being faded to.
    foreground: Foreground,
    transition: Option<Transition>,
    /// A game the shell asked for that has not mapped a toplevel yet.
    pending_game: Option<String>,
    dim: Fade,
}

/// The cross-fade in progress: `from` is drawn opaque, the foreground on top
/// of it with `progress` as its opacity.
#[derive(Debug, Clone, PartialEq)]
pub struct Crossfade<'a> {
    pub from: &'a Foreground,
    pub progress: f32,
}

impl Stage {
    pub fn new(now: Instant) -> Stage {
        Stage {
            foreground: Foreground::Home,
            transition: None,
            pending_game: None,
            dim: Fade::new(now),
        }
    }

    /// The foreground shown, or being faded to. Focus follows it.
    pub fn foreground(&self) -> &Foreground {
        &self.foreground
    }

    pub fn crossfade(&self, now: Instant) -> Option<Crossfade<'_>> {
        self.transition.as_ref().map(|t| Crossfade {
            from: &t.from,
            progress: eased_progress(t.started, now, TRANSITION),
        })
    }

    /// Opacity of the dimming layer under overlays, from 0 to 1.
    pub fn dim(&self, now: Instant) -> f32 {
        self.dim.value(now)
    }

    /// Fades the dimming layer to opacity `level`. Returns whether a fade
    /// started; its end is to be reported with `end_dim`, after `DIM_FADE`.
    pub fn set_dim(&mut self, level: f32, now: Instant) -> bool {
        self.dim.set(level, now)
    }

    /// The opacity the dimming layer has or is fading to.
    pub fn dim_target(&self) -> f32 {
        self.dim.target
    }

    /// Ends the running dimming fade, when its time is up.
    pub fn end_dim(&mut self) {
        self.dim.ended = true;
    }

    /// Ends the running cross-fade, when its time is up. Returns the
    /// foreground to report, if a cross-fade ran.
    pub fn finish(&mut self) -> Option<&Foreground> {
        self.transition.take().map(|_| &self.foreground)
    }

    /// Whether a cross-fade runs; its completion reports the foreground.
    pub fn in_transition(&self) -> bool {
        self.transition.is_some()
    }

    /// How long the running cross-fade still lasts.
    pub fn transition_left(&self, now: Instant) -> Duration {
        self.transition.as_ref().map_or(Duration::ZERO, |t| {
            (t.started + TRANSITION).saturating_duration_since(now)
        })
    }

    /// Whether something still moves, so outputs must be redrawn.
    pub fn is_animating(&self) -> bool {
        self.transition.is_some() || !self.dim.ended
    }

    pub fn show_home(&mut self, now: Instant) -> Request {
        self.pending_game = None;
        self.switch_to(Foreground::Home, now)
    }

    /// Asks for a game. `mapped` tells whether it has mapped a toplevel; if
    /// it has not, the request waits for `game_mapped`.
    pub fn show_game(
        &mut self,
        instance_id: &str,
        connected: bool,
        mapped: bool,
        now: Instant,
    ) -> Request {
        if !connected {
            self.pending_game = None;
            return Request::Unchanged;
        }
        if mapped {
            self.pending_game = None;
            self.switch_to(Foreground::Game(instance_id.to_owned()), now)
        } else {
            self.pending_game = Some(instance_id.to_owned());
            Request::Pending
        }
    }

    pub fn game_mapped(&mut self, instance_id: &str, now: Instant) -> Request {
        if self.pending_game.as_deref() == Some(instance_id) {
            self.pending_game = None;
            self.switch_to(Foreground::Game(instance_id.to_owned()), now)
        } else {
            Request::Ignored
        }
    }

    /// A game disconnected: if it was the foreground, home takes its place;
    /// if the shell was waiting for it, the wait ends unanswered.
    pub fn game_gone(&mut self, instance_id: &str, now: Instant) -> Request {
        let was_pending = self.pending_game.as_deref() == Some(instance_id);
        if was_pending {
            self.pending_game = None;
        }
        if let Some(transition) = &mut self.transition
            && transition.from == Foreground::Game(instance_id.to_owned())
        {
            if self.foreground == Foreground::Home {
                self.transition = None;
                return Request::Unchanged;
            }
            transition.from = Foreground::Home;
        }
        if self.foreground == Foreground::Game(instance_id.to_owned()) {
            self.switch_to(Foreground::Home, now)
        } else if was_pending {
            Request::Unchanged
        } else {
            Request::Ignored
        }
    }

    fn switch_to(&mut self, foreground: Foreground, now: Instant) -> Request {
        if self.foreground == foreground {
            return Request::Unchanged;
        }
        // A return to where the running cross-fade comes from runs it
        // backwards from where it is: the curve is symmetric, so swapping
        // the foregrounds and the progress leaves the picture unchanged. A
        // change to a third foreground fades from the one that was coming.
        let started = match &self.transition {
            Some(running) if running.from == foreground => {
                let left = 1.0 - progress(running.started, now, TRANSITION);
                now.checked_sub(TRANSITION.mul_f32(left)).unwrap_or(now)
            }
            _ => now,
        };
        let from = std::mem::replace(&mut self.foreground, foreground);
        self.transition = Some(Transition { from, started });
        Request::Started
    }
}

/// What a request did to the foreground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// A cross-fade started; the foreground is reported when it completes.
    Started,
    /// The request waits for the game to map a toplevel.
    Pending,
    /// A request of the shell changes nothing; the current foreground is
    /// reported at once, or when the running cross-fade completes.
    Unchanged,
    /// An event that does not concern the foreground; nothing is reported.
    Ignored,
}

/// How far a fade of `length` that began at `started` is at `now`, eased.
pub fn eased_progress(started: Instant, now: Instant, length: Duration) -> f32 {
    ease(progress(started, now, length))
}

fn progress(started: Instant, now: Instant, length: Duration) -> f32 {
    let elapsed = now.saturating_duration_since(started);
    (elapsed.as_secs_f32() / length.as_secs_f32()).min(1.0)
}

/// Ease-in-out (smoothstep).
fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(id: &str) -> Foreground {
        Foreground::Game(id.to_owned())
    }

    #[test]
    fn a_game_becomes_the_foreground_once_it_maps() {
        let start = Instant::now();
        let mut stage = Stage::new(start);
        assert_eq!(stage.show_game("a", true, false, start), Request::Pending);
        assert_eq!(stage.foreground(), &Foreground::Home);
        assert_eq!(stage.game_mapped("b", start), Request::Ignored);
        assert_eq!(stage.game_mapped("a", start), Request::Started);
        assert_eq!(stage.foreground(), &game("a"));
        assert!(
            stage
                .crossfade(start)
                .is_some_and(|c| c.from == &Foreground::Home)
        );
        assert_eq!(stage.finish(), Some(&game("a")));
        assert_eq!(stage.finish(), None);
        assert!(stage.crossfade(start + TRANSITION).is_none());
    }

    #[test]
    fn unknown_games_and_repeated_requests_change_nothing() {
        let start = Instant::now();
        let mut stage = Stage::new(start);
        assert_eq!(
            stage.show_game("a", false, false, start),
            Request::Unchanged
        );
        assert_eq!(stage.show_home(start), Request::Unchanged);
        assert_eq!(stage.show_game("a", true, true, start), Request::Started);
        assert_eq!(stage.show_game("a", true, true, start), Request::Unchanged);
    }

    #[test]
    fn home_takes_over_when_the_foreground_game_goes() {
        let start = Instant::now();
        let mut stage = Stage::new(start);
        stage.show_game("a", true, true, start);
        stage.finish();
        assert_eq!(stage.game_gone("b", start), Request::Ignored);
        assert_eq!(stage.game_gone("a", start + TRANSITION), Request::Started);
        assert_eq!(stage.foreground(), &Foreground::Home);
    }

    #[test]
    fn a_return_mid_fade_runs_it_backwards() {
        let start = Instant::now();
        let mut stage = Stage::new(start);
        stage.show_game("a", true, true, start);
        let back = start + TRANSITION.mul_f32(0.4);
        let shown = stage.crossfade(back).map_or(0.0, |c| c.progress);
        assert_eq!(stage.show_home(back), Request::Started);

        let fade = stage.crossfade(back);
        assert!(fade.is_some_and(|c| c.from == &game("a")));
        let home = stage.crossfade(back).map_or(0.0, |c| c.progress);
        assert!((home - (1.0 - shown)).abs() < 1e-3);
        let left = stage.transition_left(back).as_secs_f32();
        assert!((left - TRANSITION.as_secs_f32() * 0.4).abs() < 1e-3);
    }

    #[test]
    fn a_game_gone_mid_fade_is_not_drawn() {
        let start = Instant::now();
        let mut stage = Stage::new(start);
        stage.show_game("a", true, true, start);
        stage.finish();
        stage.show_game("b", true, true, start + TRANSITION);
        stage.game_gone("a", start + TRANSITION);
        assert!(
            stage
                .crossfade(start + TRANSITION)
                .is_some_and(|c| c.from == &Foreground::Home)
        );
    }

    #[test]
    fn a_game_gone_while_fading_home_ends_the_fade() {
        let start = Instant::now();
        let mut stage = Stage::new(start);
        stage.show_game("a", true, true, start);
        stage.finish();
        stage.show_home(start + TRANSITION);
        assert_eq!(stage.game_gone("a", start + TRANSITION), Request::Unchanged);
        assert!(!stage.in_transition());
    }

    #[test]
    fn a_pending_game_is_dropped_by_show_home_or_its_departure() {
        let start = Instant::now();
        let mut stage = Stage::new(start);
        stage.show_game("a", true, false, start);
        stage.show_home(start);
        assert_eq!(stage.game_mapped("a", start), Request::Ignored);
        stage.show_game("a", true, false, start);
        assert_eq!(stage.game_gone("a", start), Request::Unchanged);
        assert_eq!(stage.game_mapped("a", start), Request::Ignored);
    }

    #[test]
    fn dimming_fades_in_and_out_from_where_it_is() {
        let start = Instant::now();
        let mut stage = Stage::new(start);
        assert_eq!(stage.dim(start), 0.0);
        assert!(!stage.is_animating());
        assert!(stage.set_dim(0.6, start));
        assert!(!stage.set_dim(0.6, start));
        assert!(stage.is_animating());
        assert_eq!(stage.dim(start + DIM_FADE), 0.6);
        let half = start + DIM_FADE + DIM_FADE / 2;
        assert!(stage.set_dim(0.0, start + DIM_FADE));
        let midway = stage.dim(half);
        assert!(midway > 0.0 && midway < 1.0);
        assert!(stage.set_dim(0.6, half));
        assert!((stage.dim(half) - midway).abs() < 1e-6);
        stage.end_dim();
        assert!(!stage.is_animating());
        assert_eq!(stage.dim(half), 0.6);
    }
}
