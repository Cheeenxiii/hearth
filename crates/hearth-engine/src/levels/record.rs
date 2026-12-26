//! What is remembered of the games played, and the level it gives the next start of one.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Scale, Stretch};
use crate::control::Speed;

/// Stretches of play kept for a game: ten minutes of them.
const KEPT: usize = 40;
/// Late stretches, and their part of those kept, that take a level away: two minutes of them,
/// which are more than one scene.
const LATE: usize = 8;
const LATE_PART: f64 = 0.25;
/// Stretches, nearly all with time to spare, that give a level more.
const SPARE: usize = 20;
const SPARE_PART: f64 = 0.9;
/// Stretches in time that make a good start, and that each late one takes besides: a long
/// load, or one scene.
const GOOD: usize = 8;
/// Good starts in a row before the next level is tried without the timings' word for it. Each
/// failure of that level doubles them, up to a limit.
const GOOD_STARTS: u32 = 3;
const FAILURES: u32 = 4;
/// The part of the stretches of a start that make it slow when no level makes up for them, if
/// there are also `LATE` of them, and the slow starts in a row that say so of the game.
const SLOW_PART: f64 = 0.5;
const SLOW_STARTS: u32 = 3;
/// The games played last whose levels tell of the first start of another, and how many it
/// takes to start one higher than what the driver reports allows.
const RECENT: usize = 8;
const ENOUGH: usize = 3;

/// What is remembered of one game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Game {
    /// The level it was last played at.
    pub scale: Scale,
    /// The latest stretches at that level, oldest first, a letter each.
    #[serde(with = "letters")]
    stretches: Vec<Stretch>,
    /// Good starts in a row at that level.
    good_starts: u32,
    /// Slow starts since the last good one.
    slow_starts: u32,
    /// Nothing was measured at that level yet, nor did a game end in order: a start of which
    /// no more is known, as when the driver crashes, is a failure of the level.
    untried: bool,
    /// The levels that failed since they last were good.
    failures: BTreeMap<String, Failures>,
    /// Which start of all games it was last played at.
    start: u64,
}

/// How often a level failed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Failures {
    count: u32,
    /// Once at least because the GPU did not keep up, which tells of other games too.
    late: bool,
}

impl Game {
    fn at(scale: Scale, failures: BTreeMap<String, Failures>) -> Game {
        Game {
            scale,
            stretches: Vec::new(),
            good_starts: 0,
            slow_starts: 0,
            untried: true,
            failures,
            start: 0,
        }
    }

    /// The same game at its next start, with the level that its last ones call for among
    /// `scales`, which go up.
    fn next_start(mut self, scales: &[Scale]) -> Game {
        let below = scales.iter().rfind(|&&scale| scale < self.scale).copied();
        let above = scales.iter().find(|&&scale| scale > self.scale).copied();
        if !scales.contains(&self.scale) {
            // The engine has other levels now.
            return match below.or(above) {
                Some(scale) => Game::at(scale, self.failures),
                None => self,
            };
        }
        if self.good_starts >= GOOD_STARTS {
            self.failures.remove(&self.scale.to_string());
        }
        if let Some(below) = below
            && (self.untried || self.is_late())
        {
            return self.failed(below);
        }
        if let Some(above) = above {
            let failures = self.failures.get(&above.to_string());
            let failures = failures.map_or(0, |failures| failures.count);
            let foreseen = failures == 0 && self.has_time_to_spare();
            if foreseen || self.good_starts >= GOOD_STARTS << failures.min(FAILURES) {
                return Game::at(above, self.failures);
            }
        }
        self
    }

    /// The same game at the level `below`, since its own failed.
    fn failed(mut self, below: Scale) -> Game {
        let late = !self.untried;
        let failures = self.failures.entry(self.scale.to_string()).or_default();
        failures.count = failures.count.saturating_add(1).min(FAILURES);
        failures.late |= late;
        Game {
            start: self.start,
            slow_starts: self.slow_starts,
            ..Game::at(below, self.failures)
        }
    }

    fn part(&self, stretch: Stretch) -> (usize, f64) {
        let count = self.stretches.iter().filter(|&&s| s == stretch).count();
        (count, count as f64 / self.stretches.len().max(1) as f64)
    }

    /// The GPU does not keep up at this level.
    fn is_late(&self) -> bool {
        let (count, part) = self.part(Stretch::GpuLate);
        count >= LATE && part >= LATE_PART
    }

    fn has_time_to_spare(&self) -> bool {
        self.stretches.len() >= SPARE
            && self.part(Stretch::Spare).1 >= SPARE_PART
            && self.part(Stretch::GpuLate).0 == 0
    }

    /// Whether the GPU did not keep up at a level above its own.
    fn went_down(&self) -> bool {
        self.failures
            .iter()
            .filter(|(_, failures)| failures.late)
            .filter_map(|(scale, _)| scale.parse::<Scale>().ok())
            .any(|failed| failed > self.scale)
    }
}

/// The games played on one machine as it is now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Games(BTreeMap<String, Game>);

impl Games {
    /// Starts `game` at one of `scales`, which go up. `reported` is the level that the drivers'
    /// report gives a first start.
    ///
    /// The start is to be kept before the game draws: see [`Game::untried`].
    pub fn start(&mut self, game: &str, scales: &[Scale], reported: Scale) -> Play {
        let mut next = match self.0.get(game) {
            Some(game) => game.clone().next_start(scales),
            None => Game::at(self.first(scales, reported), BTreeMap::new()),
        };
        let latest = self.0.values().map(|game| game.start).max();
        next.start = latest.unwrap_or(0).saturating_add(1);
        self.0.insert(game.to_owned(), next.clone());
        Play {
            lightest: scales.first().is_none_or(|&scale| scale >= next.scale),
            game: next,
            in_time: 0,
            late: 0,
            without_remedy: 0,
        }
    }

    /// The level of a game never played: lower than `reported` when one of the last games went
    /// down, higher when several do better.
    fn first(&self, scales: &[Scale], reported: Scale) -> Scale {
        let is_known = |game: &&Game| game.good_starts > 0 || game.went_down();
        let mut known: Vec<&Game> = self.0.values().filter(is_known).collect();
        known.sort_unstable_by_key(|game| std::cmp::Reverse(game.start));
        known.truncate(RECENT);
        let least = |games: &mut dyn Iterator<Item = &&Game>| {
            games
                .map(|game| game.scale)
                .min()
                .filter(|scale| scales.contains(scale))
        };
        let lowered = least(&mut known.iter().filter(|game| game.went_down()));
        if let Some(lowered) = lowered.filter(|&scale| scale < reported) {
            return lowered;
        }
        least(&mut known.iter())
            .filter(|&scale| scale > reported && known.len() >= ENOUGH)
            .unwrap_or(reported)
    }

    /// Keeps what `play` showed of `game`.
    pub fn keep(&mut self, game: &str, play: &Play) {
        self.0.insert(game.to_owned(), play.so_far());
    }
}

/// A game being played, from its start to its end.
#[derive(Clone, Debug)]
pub struct Play {
    game: Game,
    /// Stretches in time since the start, and late.
    in_time: usize,
    late: usize,
    /// Those of the late ones that a lighter level would not help.
    without_remedy: usize,
    /// No level is below its own.
    lightest: bool,
}

impl Play {
    pub fn scale(&self) -> Scale {
        self.game.scale
    }

    /// Adds a stretch of play. Returns whether it is the first at this level.
    pub fn went(&mut self, stretch: Stretch) -> bool {
        let stretches = &mut self.game.stretches;
        stretches.push(stretch);
        let excess = stretches.len().saturating_sub(KEPT);
        stretches.drain(..excess);
        match stretch {
            Stretch::Spare | Stretch::Steady => self.in_time += 1,
            Stretch::GpuLate | Stretch::Late => self.late += 1,
        }
        if stretch == Stretch::Late || stretch == Stretch::GpuLate && self.lightest {
            self.without_remedy += 1;
        }
        std::mem::take(&mut self.game.untried)
    }

    /// The game ends in order, however short it was.
    pub fn ended(&mut self) {
        tracing::info!(
            scale = self.game.scale,
            stretches = letters::text(&self.game.stretches),
            slow_starts = self.slow_starts(),
            "game measured"
        );
        self.game.untried = false;
    }

    /// The GPU does not keep up at this level: the next start would be at one below.
    pub fn is_late(&self) -> bool {
        self.game.is_late()
    }

    /// What this start and those before it say of the console: it keeps up since the last good
    /// start, and does not after a few slow ones.
    pub fn speed(&self) -> Option<Speed> {
        if self.slow_starts() >= SLOW_STARTS {
            Some(Speed::Slow)
        } else {
            (self.so_far().good_starts > 0).then_some(Speed::InTime)
        }
    }

    fn slow_starts(&self) -> u32 {
        let measured = (self.in_time + self.late) as f64;
        if self.is_good() {
            0
        } else if self.without_remedy >= LATE && self.without_remedy as f64 >= measured * SLOW_PART
        {
            self.game.slow_starts.saturating_add(1)
        } else {
            self.game.slow_starts
        }
    }

    /// Enough of the start was in time, and little of it late.
    fn is_good(&self) -> bool {
        self.in_time >= GOOD && !self.has_failed()
    }

    /// More of the start was late than a good one may have.
    fn has_failed(&self) -> bool {
        self.late * GOOD > self.in_time
    }

    /// Goes on at the level `below`, the `lightest` or not.
    pub fn go_down(&mut self, below: Scale, lightest: bool) {
        self.game.untried = false;
        self.game = self.game.clone().failed(below);
        self.in_time = 0;
        self.late = 0;
        self.without_remedy = 0;
        self.lightest = lightest;
    }

    /// The game as it would be remembered if it ended now.
    fn so_far(&self) -> Game {
        let mut game = self.game.clone();
        if self.has_failed() {
            game.good_starts = 0;
        } else if self.is_good() {
            game.good_starts = game.good_starts.saturating_add(1);
        }
        game.slow_starts = self.slow_starts();
        game
    }
}

/// Stretches as text, a letter each.
mod letters {
    use serde::de::Error as _;
    use serde::{Deserialize as _, Deserializer, Serializer};

    use super::Stretch;

    const LETTERS: [(char, Stretch); 4] = [
        ('+', Stretch::Spare),
        ('=', Stretch::Steady),
        ('g', Stretch::GpuLate),
        ('l', Stretch::Late),
    ];

    pub fn text(stretches: &[Stretch]) -> String {
        stretches
            .iter()
            .filter_map(|stretch| LETTERS.iter().find(|(_, known)| known == stretch))
            .map(|(letter, _)| letter)
            .collect()
    }

    pub fn serialize<S: Serializer>(
        stretches: &[Stretch],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&text(stretches))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<Stretch>, D::Error> {
        String::deserialize(deserializer)?
            .chars()
            .map(|letter| {
                LETTERS
                    .iter()
                    .find(|(known, _)| *known == letter)
                    .map(|&(_, stretch)| stretch)
                    .ok_or_else(|| D::Error::custom("not a stretch of play"))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCALES: [Scale; 4] = [1, 2, 3, 4];
    const GAME: &str = "/games/a.iso";

    /// A game played from one start to the next.
    struct Played {
        games: Games,
        reported: Scale,
    }

    impl Played {
        fn from(reported: Scale) -> Played {
            Played {
                games: Games::default(),
                reported,
            }
        }

        /// The next start of `game`, which it does not make.
        fn start(&self, game: &str) -> Play {
            self.games.clone().start(game, &SCALES, self.reported)
        }

        /// Starts `game` and plays `stretches` of it. Returns the level it was played at.
        fn play(&mut self, game: &str, stretches: &[Stretch]) -> Scale {
            let mut play = self.games.start(game, &SCALES, self.reported);
            for stretch in stretches {
                play.went(*stretch);
            }
            play.ended();
            self.games.keep(game, &play);
            play.scale()
        }
    }

    const EVENING: usize = 40;

    #[test]
    fn a_first_start_follows_the_report() {
        let played = Played::from(3);
        assert_eq!(played.start(GAME).scale(), 3);
    }

    #[test]
    fn a_game_too_heavy_goes_down_a_level_at_each_start() {
        let mut played = Played::from(3);
        let scales: Vec<Scale> = (0..4)
            .map(|_| played.play(GAME, &[Stretch::GpuLate; EVENING]))
            .collect();
        assert_eq!(scales, [3, 2, 1, 1]);
    }

    #[test]
    fn one_heavy_scene_or_a_slow_processor_takes_no_level_away() {
        let mut played = Played::from(3);
        let mut scene = [Stretch::Steady; EVENING];
        scene[10..17].fill(Stretch::GpuLate);
        played.play(GAME, &scene);
        assert_eq!(played.play(GAME, &[Stretch::Late; EVENING]), 3);
        assert_eq!(played.start(GAME).scale(), 3);
    }

    #[test]
    fn short_starts_add_up() {
        let mut played = Played::from(3);
        for _ in 0..4 {
            assert_eq!(played.play(GAME, &[Stretch::GpuLate; 2]), 3);
        }
        assert_eq!(played.start(GAME).scale(), 2);
    }

    #[test]
    fn a_light_game_goes_up_a_level_at_each_start_to_the_richest() {
        let mut played = Played::from(1);
        let scales: Vec<Scale> = (0..5)
            .map(|_| played.play(GAME, &[Stretch::Spare; SPARE]))
            .collect();
        assert_eq!(scales, [1, 2, 3, 4, 4]);
    }

    #[test]
    fn a_level_never_tried_is_tried_after_a_few_good_starts() {
        let mut played = Played::from(1);
        let scales: Vec<Scale> = (0..7)
            .map(|_| played.play(GAME, &[Stretch::Steady; GOOD]))
            .collect();
        assert_eq!(scales, [1, 1, 1, 2, 2, 2, 3]);
        // Starts too short to tell, or late, do not count.
        let mut played = Played::from(1);
        for _ in 0..20 {
            played.play(GAME, &[Stretch::Steady; GOOD - 1]);
        }
        for late in [Stretch::Late, Stretch::GpuLate] {
            played.play(GAME, &[Stretch::Steady; GOOD]);
            played.play(GAME, &[Stretch::Steady; GOOD]);
            let mut stretches = [Stretch::Steady; EVENING];
            stretches[3..10].fill(late);
            played.play(GAME, &stretches);
        }
        assert_eq!(played.start(GAME).scale(), 1);
    }

    /// Each start has a long load.
    #[test]
    fn one_late_stretch_does_not_hold_a_game_down() {
        let mut start = [Stretch::Steady; GOOD + 1];
        for late in [Stretch::Late, Stretch::GpuLate] {
            start[0] = late;
            let mut played = Played::from(1);
            for _ in 0..3 {
                assert_eq!(played.play(GAME, &start), 1);
            }
            assert_eq!(played.start(GAME).scale(), 2);
        }
        let mut start = [Stretch::Spare; SPARE];
        start[0] = Stretch::Late;
        let mut played = Played::from(1);
        played.play(GAME, &start);
        assert_eq!(played.start(GAME).scale(), 2);
    }

    /// The driver crashes, or the game never answers: nothing is kept after the start.
    #[test]
    fn a_level_that_ends_a_game_without_a_word_has_failed() {
        let mut played = Played::from(3);
        assert_eq!(played.games.start(GAME, &SCALES, 3).scale(), 3);
        assert_eq!(played.play(GAME, &[Stretch::Spare; SPARE]), 2);
        // Its failure is remembered, so it is not tried at once.
        assert_eq!(played.games.start(GAME, &SCALES, 3).scale(), 2);
        // A crash at a level that was played says nothing of it.
        assert_eq!(played.start(GAME).scale(), 2);
        // Nor of other games: this one may be damaged.
        assert_eq!(played.start("/games/b.iso").scale(), 3);
    }

    #[test]
    fn a_pause_does_not_tell_that_a_level_is_good() {
        let mut played = Played::from(3);
        let mut play = played.games.start(GAME, &SCALES, 3);
        played.games.keep(GAME, &play);
        assert_eq!(played.start(GAME).scale(), 2);
        assert!(play.went(Stretch::Steady));
        assert!(!play.went(Stretch::Steady));
        played.games.keep(GAME, &play);
        assert_eq!(played.start(GAME).scale(), 3);
    }

    /// A machine that draws level 1 in time and never level 2.
    #[test]
    fn a_level_that_fails_is_tried_less_and_less_often() {
        let mut played = Played::from(1);
        let mut tried = Vec::new();
        for start in 0..160 {
            let late = played.start(GAME).scale() > 1;
            let stretch = if late {
                Stretch::GpuLate
            } else {
                Stretch::Spare
            };
            if played.play(GAME, &[stretch; GOOD]) == 2 {
                tried.push(start);
            }
        }
        let waits: Vec<i32> = tried.windows(2).map(|pair| pair[1] - pair[0] - 1).collect();
        assert_eq!(waits, [6, 12, 24, 48, 48]);
    }

    /// A handheld short of watts for an evening gets its level back, and a later failure
    /// counts as the first.
    #[test]
    fn a_level_that_is_good_again_forgets_its_failures() {
        let mut played = Played::from(2);
        played.play(GAME, &[Stretch::GpuLate; EVENING]);
        for _ in 0..6 {
            assert_eq!(played.play(GAME, &[Stretch::Steady; GOOD]), 1);
        }
        for _ in 0..3 {
            assert_eq!(played.play(GAME, &[Stretch::Steady; GOOD]), 2);
        }
        assert_eq!(played.play(GAME, &[Stretch::GpuLate; EVENING]), 3);
        assert_eq!(played.play(GAME, &[Stretch::GpuLate; EVENING]), 2);
        for _ in 0..6 {
            assert_eq!(played.play(GAME, &[Stretch::Steady; GOOD]), 1);
        }
        assert_eq!(played.start(GAME).scale(), 2);
    }

    #[test]
    fn the_last_games_played_correct_a_first_start() {
        // Down as soon as one game went down.
        let mut played = Played::from(3);
        played.play("/games/heavy.iso", &[Stretch::GpuLate; EVENING]);
        played.play("/games/heavy.iso", &[Stretch::Steady; GOOD]);
        assert_eq!(played.start(GAME).scale(), 2);
        // Up once several are known to do better than the report says, to the least of them.
        let mut played = Played::from(1);
        for (count, game) in ["/games/b.iso", "/games/c.iso", "/games/d.iso"]
            .into_iter()
            .enumerate()
        {
            assert_eq!(played.start(GAME).scale(), 1, "{count} games");
            for _ in 0..=2 + count {
                played.play(game, &[Stretch::Spare; SPARE]);
            }
        }
        assert_eq!(played.start(GAME).scale(), 3);
        // A game that only started low because of another holds no other down.
        let mut played = Played::from(3);
        played.play("/games/heavy.iso", &[Stretch::GpuLate; EVENING]);
        played.play("/games/heavy.iso", &[Stretch::Steady; GOOD]);
        for game in 0..RECENT {
            assert_eq!(played.play(&game.to_string(), &[Stretch::Steady; GOOD]), 2);
        }
        assert_eq!(played.start(GAME).scale(), 3);
    }

    /// Whether the console keeps up with a game, after each of its `starts`.
    fn speeds(reported: Scale, starts: &[impl AsRef<[Stretch]>]) -> Vec<Option<Speed>> {
        let mut played = Played::from(reported);
        starts
            .iter()
            .map(|stretches| {
                played.play(GAME, stretches.as_ref());
                played.start(GAME).speed()
            })
            .collect()
    }

    const SLOW: Option<Speed> = Some(Speed::Slow);
    const IN_TIME: Option<Speed> = Some(Speed::InTime);

    #[test]
    fn a_game_late_at_the_lightest_level_is_slow_after_a_few_starts() {
        let late = [Stretch::GpuLate; EVENING];
        assert_eq!(speeds(1, &[late; 3]), [None, None, SLOW]);
        // Two starts at richer levels tell nothing of the lightest.
        assert_eq!(speeds(3, &[late; 5]), [None, None, None, None, SLOW]);
    }

    #[test]
    fn a_game_that_the_processor_holds_back_is_slow_at_any_level() {
        let late = [Stretch::Late; LATE];
        assert_eq!(speeds(3, &[late; 3]), [None, None, SLOW]);
        // The GPU is late too now and then, which takes a level away and changes nothing else.
        let mut both = [Stretch::Late; EVENING];
        both[..12].fill(Stretch::GpuLate);
        let evenings = [[Stretch::Late; EVENING]; 3];
        assert_eq!(
            speeds(3, &[evenings[0], evenings[1], evenings[2], both]),
            [None, None, SLOW, SLOW]
        );
    }

    #[test]
    fn a_game_now_and_then_late_is_not_slow() {
        let mut scenes = [Stretch::Steady; EVENING];
        scenes[..15].fill(Stretch::Late);
        assert_eq!(speeds(1, &[scenes; 6]), [None; 6]);
        assert_eq!(speeds(1, &[[Stretch::Late; LATE - 1]; 6]), [None; 6]);
    }

    #[test]
    fn one_good_start_is_enough_not_to_be_slow() {
        let late: &[Stretch] = &[Stretch::Late; EVENING];
        let good: &[Stretch] = &[Stretch::Steady; GOOD];
        assert_eq!(
            speeds(1, &[late, late, late, good, late, late, late]),
            [None, None, SLOW, IN_TIME, None, None, SLOW]
        );
        assert_eq!(
            speeds(1, &[late, late, good, late]),
            [None, None, IN_TIME, None]
        );
    }

    #[test]
    fn a_level_left_in_play_has_failed() {
        let mut played = Played::from(3);
        let mut play = played.start(GAME);
        play.go_down(2, false);
        for _ in 0..GOOD {
            play.went(Stretch::Steady);
        }
        played.games.keep(GAME, &play);
        // One of the six good starts that the next try takes was made.
        for _ in 0..5 {
            assert_eq!(played.play(GAME, &[Stretch::Spare; SPARE]), 2);
        }
        assert_eq!(played.start(GAME).scale(), 3);
    }

    #[test]
    fn a_level_that_the_engine_no_longer_has_gives_way_to_the_one_below() {
        let mut played = Played::from(3);
        played.play(GAME, &[Stretch::Steady; GOOD]);
        let scale = |scales: &[Scale]| played.games.clone().start(GAME, scales, 1).scale();
        assert_eq!(scale(&[1, 2, 4]), 2);
        assert_eq!(scale(&[4, 5]), 4);
    }
}
