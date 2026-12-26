//! The rate and the whole pictures of one encoding for several guests.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use hearth_stream::{Audience, Order};

use crate::network::RATES;

const M: u32 = 1_000_000;

/// Asks for orders at each time that the audience names, for `time`.
fn orders(audience: &mut Audience, now: &mut Instant, time: Duration) -> Vec<Order> {
    let end = *now + time;
    let mut orders = Vec::new();
    loop {
        while let Some(order) = audience.order(*now) {
            orders.push(order);
        }
        match audience.wake().filter(|&wake| wake <= end) {
            Some(wake) => *now = wake.max(*now + Duration::from_millis(1)),
            None => break,
        }
    }
    *now = end;
    orders
}

const SECOND: Duration = Duration::from_secs(1);

#[test]
fn the_slowest_guest_rules_down_to_the_floor() -> Result<()> {
    let mut now = Instant::now();
    let mut audience = Audience::new(RATES);
    let places = [(); 3].map(|()| audience.join());
    assert_eq!(places, [Some(0), Some(1), Some(2)]);
    assert_eq!(audience.join(), None);
    assert_eq!(
        orders(&mut audience, &mut now, SECOND),
        [Order::Rate(RATES.start)]
    );

    // It goes up in steps, once all carry more.
    audience.measured(0, 20 * M);
    audience.measured(1, 20 * M);
    assert_eq!(orders(&mut audience, &mut now, SECOND), []);
    audience.measured(2, 7 * M);
    let steps = [Order::Rate(6 * M), Order::Rate(7 * M)];
    assert_eq!(orders(&mut audience, &mut now, 3 * SECOND), steps);

    // And down at once.
    audience.measured(1, 2 * M);
    assert_eq!(audience.order(now), Some(Order::Rate(2 * M)));

    // The weak one no longer rules after two seconds, and is back when it has some to spare.
    audience.measured(1, M / 2);
    assert_eq!(audience.order(now), Some(Order::Rate(RATES.floor)));
    let told = orders(&mut audience, &mut now, 4 * SECOND);
    assert_eq!(told.first(), Some(&Order::Weak(1, true)));
    assert_eq!(told.last(), Some(&Order::Rate(7 * M)));
    audience.measured(1, RATES.floor * 11 / 10);
    assert_eq!(orders(&mut audience, &mut now, 4 * SECOND), []);
    audience.measured(1, RATES.floor * 13 / 10);
    let told = orders(&mut audience, &mut now, 4 * SECOND);
    let back = [Order::Weak(1, false), Order::Rate(RATES.floor * 13 / 10)];
    assert_eq!(told, back);

    audience.leave(1);
    let told = orders(&mut audience, &mut now, 4 * SECOND);
    let last = told.last().context("nothing changes")?;
    assert_eq!(*last, Order::Rate(7 * M));
    assert_eq!(audience.join(), Some(1));
    Ok(())
}

#[test]
fn whole_pictures_are_made_twice_a_second_at_most() {
    let mut now = Instant::now();
    let mut audience = Audience::new(RATES);
    audience.join();
    orders(&mut audience, &mut now, SECOND);
    let mut wholes = 0;
    for _ in 0..1000 {
        audience.needs_whole();
        now += Duration::from_millis(5);
        while let Some(order) = audience.order(now) {
            assert_eq!(order, Order::Whole);
            wholes += 1;
        }
    }
    assert_eq!(wholes, 10);
}
