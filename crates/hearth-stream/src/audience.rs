//! One encoding for all who watch a game: which rate it has, when it starts again with a whole
//! picture, and who has a link too weak for it.
//!
//! - The slowest link rules, down to the floor. A rate that is too high for one goes down at
//!   once; it goes up in steps, when every link has carried more for a while.
//! - Below the floor, a guest is told that its link is too weak, and no longer rules. It gets no
//!   picture, as one it cannot carry would only be late: the sound goes on, and the link is
//!   still measured. When it carries the floor again with some to spare, the picture is back.
//! - A guest that joins is taken for a link of the starting rate until it is measured.
//! - Whole pictures are large, for every guest. However many are asked for, by whomever, they
//!   come at most twice a second.

use std::time::{Duration, Instant};

/// Most guests of a game at once.
pub const GUESTS: usize = 3;

/// How long the links have to carry more before the rate goes up.
const RISE: Duration = Duration::from_millis(500);
/// How long a link has to stay on the other side of the floor to be too weak, or no longer.
const DOUBT: Duration = Duration::from_secs(2);
/// Least time between two whole pictures that are asked for.
const WHOLE: Duration = Duration::from_millis(500);

/// Bits of a second for the pictures of a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rates {
    /// The least that looks like the game.
    pub floor: u32,
    /// That of the first pictures, before anything is known of the link.
    pub start: u32,
    /// The most that is worth it.
    pub ceiling: u32,
}

/// What the owner of the encoder has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// Encode at this many bits of a second.
    Rate(u32),
    /// Make the next picture a whole one.
    Whole,
    /// Tell the guest whether its link is too weak, with [`Host::weak`].
    ///
    /// [`Host::weak`]: crate::Host::weak
    Weak(usize, bool),
}

/// Those who watch a game.
pub struct Audience {
    rates: Rates,
    rate: u32,
    ordered: Option<u32>,
    guests: [Option<Link>; GUESTS],
    /// Since when all links carry more, and the least that they did since.
    more: Option<(Instant, u32)>,
    needs_whole: bool,
    last_whole: Option<Instant>,
}

struct Link {
    rate: u32,
    weak: bool,
    /// Since when the link is on the other side of the floor.
    doubt: Option<Instant>,
}

impl Audience {
    pub fn new(rates: Rates) -> Self {
        Self {
            rates,
            rate: rates.start,
            ordered: None,
            guests: [const { None }; GUESTS],
            more: None,
            needs_whole: false,
            last_whole: None,
        }
    }

    /// Takes a guest, and gives its place. None when there is none left.
    pub fn join(&mut self) -> Option<usize> {
        let place = self.guests.iter().position(Option::is_none)?;
        self.guests[place] = Some(Link {
            rate: self.rates.start,
            weak: false,
            doubt: None,
        });
        Some(place)
    }

    pub fn leave(&mut self, place: usize) {
        if let Some(guest) = self.guests.get_mut(place) {
            *guest = None;
        }
    }

    /// Takes what [`HostEvent::Link`] says of the link of a guest.
    ///
    /// [`HostEvent::Link`]: crate::HostEvent::Link
    pub fn measured(&mut self, place: usize, rate: u32) {
        if let Some(Some(link)) = self.guests.get_mut(place) {
            link.rate = rate;
        }
    }

    /// Takes the need of a guest for a whole picture.
    pub fn needs_whole(&mut self) {
        self.needs_whole = true;
    }

    /// What has to be done now, one thing at a time.
    pub fn order(&mut self, now: Instant) -> Option<Order> {
        if let Some(order) = self.judge(now) {
            return Some(order);
        }
        self.follow(now);
        if self.ordered != Some(self.rate) {
            self.ordered = Some(self.rate);
            return Some(Order::Rate(self.rate));
        }
        if self.needs_whole && self.last_whole.is_none_or(|last| now >= last + WHOLE) {
            self.needs_whole = false;
            self.last_whole = Some(now);
            return Some(Order::Whole);
        }
        None
    }

    /// When [`Audience::order`] may have something new, if nothing comes before.
    pub fn wake(&self) -> Option<Instant> {
        let doubts = self.guests.iter().flatten().filter_map(|link| link.doubt);
        let more = self.more.map(|(since, _)| since + RISE);
        let whole = self.last_whole.filter(|_| self.needs_whole);
        doubts
            .map(|since| since + DOUBT)
            .chain(more)
            .chain(whole.map(|last| last + WHOLE))
            .min()
    }

    /// Finds a link that became too weak, or no longer is.
    fn judge(&mut self, now: Instant) -> Option<Order> {
        let floor = self.rates.floor;
        for (place, guest) in self.guests.iter_mut().enumerate() {
            let Some(link) = guest else { continue };
            let other_side = if link.weak {
                link.rate >= floor.saturating_add(floor / 4)
            } else {
                link.rate < floor
            };
            if !other_side {
                link.doubt = None;
            } else if now >= *link.doubt.get_or_insert(now) + DOUBT {
                link.doubt = None;
                link.weak = !link.weak;
                return Some(Order::Weak(place, link.weak));
            }
        }
        None
    }

    /// Follows the slowest link that counts.
    fn follow(&mut self, now: Instant) {
        let Rates { floor, ceiling, .. } = self.rates;
        let links = self.guests.iter().flatten().filter(|link| !link.weak);
        // Without anyone to tell, the rate stays.
        let Some(slowest) = links.map(|link| link.rate).min() else {
            self.more = None;
            return;
        };
        let target = slowest.min(ceiling).max(floor);
        if target <= self.rate {
            self.rate = target;
            self.more = None;
            return;
        }
        // Not worth a change of the encoder.
        if target < ceiling && target - self.rate < self.rate / 20 {
            self.more = None;
            return;
        }
        let (since, least) = self.more.unwrap_or((now, target));
        let least = least.min(target);
        if now < since + RISE {
            self.more = Some((since, least));
            return;
        }
        self.rate = least.min(self.rate.saturating_mul(2));
        self.more = Some((now, target));
    }
}
