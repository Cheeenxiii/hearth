//! A game that is played for some seconds: what its guests see of it, and how late.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use hearth_stream::{Audience, Codec, End, GuestEvent, HostEvent, Order, Sound};

use crate::encoder::{Game, PERIOD, Screen};
use crate::network::{Meeting, Pair, RATES, Way};

/// What the console encoded, by its bytes: when, and what a decoder that has them all shows.
type Encoded = HashMap<Arc<[u8]>, (Duration, Vec<u8>)>;

struct Watcher {
    pair: Pair,
    place: usize,
    screen: Screen,
    /// When each picture was drawn, and how much later it came.
    seen: Vec<(Duration, Duration)>,
    heard: usize,
    /// When it was told that its link is too weak, or no longer.
    weak: Vec<(Duration, bool)>,
}

struct Show {
    start: Instant,
    now: Instant,
    game: Game,
    reference: Screen,
    encoded: Encoded,
    audience: Audience,
    rates: Vec<(Duration, u32)>,
    whole: bool,
    wholes: usize,
    watchers: Vec<Watcher>,
}

impl Show {
    fn new(ways: Vec<(Way, Way)>) -> Result<Self> {
        let start = Instant::now();
        let mut audience = Audience::new(RATES);
        let mut watchers = Vec::new();
        for (down, up) in ways {
            watchers.push(Watcher {
                pair: Meeting::new(Codec::H264)?.pair(start, down, up)?,
                place: audience.join().context("no place left")?,
                screen: Screen::new()?,
                seen: Vec::new(),
                heard: 0,
                weak: Vec::new(),
            });
        }
        Ok(Self {
            start,
            now: start,
            game: Game::new(RATES.start)?,
            reference: Screen::new()?,
            encoded: HashMap::new(),
            audience,
            rates: Vec::new(),
            whole: false,
            wholes: 0,
            watchers,
        })
    }

    fn play(&mut self, time: Duration) -> Result<()> {
        let end = self.now + time;
        while self.now < end {
            let drawn = self.now - self.start;
            let picture = self.game.picture(drawn, std::mem::take(&mut self.whole))?;
            self.wholes += usize::from(picture.whole);
            let shown = self.reference.show(&picture.data)?;
            self.encoded.insert(picture.data.clone(), (drawn, shown));
            let sound = Sound {
                data: Arc::from([0xfc, 1, 2, 3]),
                time: drawn,
            };
            self.now += PERIOD;
            for watcher in &mut self.watchers {
                watcher.pair.host(|host, now| {
                    host.sound(now, &sound);
                    host.picture(now, &picture);
                });
                watcher.pair.run(self.now);
                watcher.look(self.start, &self.encoded)?;
                for event in watcher.pair.host_events() {
                    match event {
                        HostEvent::Connected | HostEvent::NeedsWhole => self.audience.needs_whole(),
                        HostEvent::Link(rate) => self.audience.measured(watcher.place, rate),
                        _ => {}
                    }
                }
            }
            while let Some(order) = self.audience.order(self.now) {
                match order {
                    Order::Rate(rate) => {
                        self.game.set_rate(rate)?;
                        self.rates.push((self.now - self.start, rate));
                    }
                    Order::Whole => self.whole = true,
                    Order::Weak(place, weak) => {
                        let watcher = &mut self.watchers[place];
                        watcher.pair.host(|host, now| host.weak(now, weak));
                    }
                }
            }
        }
        Ok(())
    }
}

impl Watcher {
    fn look(&mut self, start: Instant, encoded: &Encoded) -> Result<()> {
        for (at, event) in self.pair.guest.events.drain(..) {
            match event {
                GuestEvent::Picture(picture) => {
                    let sent = encoded.get(&picture.data);
                    let (drawn, shown) = sent.context("a picture that was never sent")?;
                    ensure!(
                        self.screen.show(&picture.data)? == *shown,
                        "the picture of {drawn:?} looks otherwise than it was drawn"
                    );
                    self.seen.push((*drawn, at - start - *drawn));
                }
                GuestEvent::Sound(..) => self.heard += 1,
                GuestEvent::Weak(weak) => self.weak.push((at - start, weak)),
                _ => {}
            }
        }
        Ok(())
    }

    /// The delay that `part` of a hundred pictures do not pass, of those drawn after `since`.
    fn delay(&self, since: Duration, part: usize) -> Duration {
        let after = self.seen.iter().filter(|(drawn, _)| *drawn >= since);
        let mut delays: Vec<_> = after.map(|(_, delay)| *delay).collect();
        delays.sort();
        let index = (delays.len() * part / 100).min(delays.len().saturating_sub(1));
        delays.get(index).copied().unwrap_or(Duration::MAX)
    }

    /// The longest time without a new picture.
    fn longest_stop(&self) -> Duration {
        let came = |(drawn, delay): &(Duration, Duration)| *drawn + *delay;
        let pairs = self.seen.windows(2);
        pairs
            .map(|pair| came(&pair[1]).saturating_sub(came(&pair[0])))
            .max()
            .unwrap_or(Duration::MAX)
    }

    fn report(&self, name: &str) {
        println!(
            "{name}: {} pictures, {} sounds; {:?} late, 99 of 100 below {:?}, all below {:?}; \
             longest stop {:?}",
            self.seen.len(),
            self.heard,
            self.delay(Duration::ZERO, 50),
            self.delay(Duration::ZERO, 99),
            self.delay(Duration::ZERO, 100),
            self.longest_stop(),
        );
    }
}

const SECOND: Duration = Duration::from_secs(1);

const fn milliseconds(number: u64) -> Duration {
    Duration::from_millis(number)
}

#[test]
fn three_guests_with_losses_see_only_what_was_drawn() -> Result<()> {
    let ways = [1, 3, 5].map(|loss| (Way::poor(loss), Way::poor(loss)));
    let mut show = Show::new(ways.to_vec())?;
    show.play(12 * SECOND)?;
    println!("rates {:?}, {} whole", show.rates, show.wholes);
    for (watcher, loss) in show.watchers.iter().zip([1, 3, 5]) {
        watcher.report(&format!("{loss} %"));
    }
    for (watcher, late) in show.watchers.iter().zip([60, 100, 250]) {
        assert!(watcher.seen.len() > 600);
        assert!(watcher.delay(Duration::ZERO, 50) < milliseconds(20));
        assert!(watcher.delay(Duration::ZERO, 99) < milliseconds(late));
        assert!(watcher.longest_stop() < milliseconds(700));
    }
    Ok(())
}

#[test]
fn a_cut_of_two_seconds_is_lived_through() -> Result<()> {
    let cut = Way::cut(3 * SECOND..5 * SECOND);
    let mut show = Show::new(vec![(cut.clone(), cut)])?;
    show.play(7 * SECOND)?;
    let watcher = &show.watchers[0];
    watcher.report("a cut of 2 s");
    assert!(watcher.pair.host.over.is_none() && watcher.pair.guest.over.is_none());
    assert!(watcher.longest_stop() < milliseconds(2500));
    assert!(watcher.delay(5 * SECOND + milliseconds(500), 100) < milliseconds(50));
    Ok(())
}

#[test]
fn a_cut_of_four_seconds_ends_both() -> Result<()> {
    let cut = Way::cut(2 * SECOND..6 * SECOND);
    let mut show = Show::new(vec![(cut.clone(), cut)])?;
    show.play(6 * SECOND)?;
    let pair = &show.watchers[0].pair;
    for over in [&pair.host.over, &pair.guest.over] {
        let (at, end) = over.as_ref().context("it goes on")?;
        assert_eq!(*end, End::Silent);
        assert!(*at - show.start < 5 * SECOND + milliseconds(100));
    }
    Ok(())
}

#[test]
fn the_rate_follows_a_narrow_link() -> Result<()> {
    let mut show = Show::new(vec![(Way::narrow(4_000_000), Way::new())])?;
    show.play(15 * SECOND)?;
    println!("rates {:?}, {} whole", show.rates, show.wholes);
    let watcher = &show.watchers[0];
    watcher.report("4 Mb/s");
    assert!(watcher.weak.is_empty());
    assert!(watcher.seen.len() > 800);
    assert!(watcher.delay(2 * SECOND, 50) < milliseconds(30));
    assert!(watcher.delay(2 * SECOND, 95) < milliseconds(120));
    Ok(())
}

#[test]
fn a_weak_guest_leaves_the_others_their_picture() -> Result<()> {
    let ways = vec![(Way::new(), Way::new()), (Way::new(), Way::new())];
    let mut show = Show::new(ways)?;
    show.play(2 * SECOND)?;
    show.watchers[1].pair.down.rate = Some(700_000);
    show.play(8 * SECOND)?;
    show.watchers[1].pair.down.rate = None;
    show.play(10 * SECOND)?;
    println!("rates {:?}, {} whole", show.rates, show.wholes);
    let [strong, weak] = &show.watchers[..] else {
        unreachable!("there are two");
    };
    strong.report("the strong");
    weak.report("the weak");
    println!("{:?}", weak.weak);
    assert!(strong.weak.is_empty());
    assert!(strong.seen.len() > 1150);
    assert!(strong.longest_stop() < milliseconds(50));
    let told: Vec<_> = weak.weak.iter().map(|(_, weak)| *weak).collect();
    assert_eq!(told, [true, false]);
    // The sound goes on.
    assert!(weak.heard > 1000);
    let last = weak.seen.last().context("it saw nothing")?;
    assert!(last.0 > 19 * SECOND);
    Ok(())
}

/// Whoever is on the network can send datagrams that look like those of either end.
#[test]
fn forged_datagrams_change_nothing() -> Result<()> {
    let mut show = Show::new(vec![(Way::new(), Way::new())])?;
    // Before both have their keys, whoever can change a datagram on its way can prevent all.
    show.play(SECOND)?;
    show.watchers[0].pair.forged = true;
    show.play(4 * SECOND)?;
    let watcher = &show.watchers[0];
    watcher.report("with forged datagrams");
    assert!(watcher.seen.len() > 290);
    assert!(watcher.longest_stop() < milliseconds(50));
    Ok(())
}
