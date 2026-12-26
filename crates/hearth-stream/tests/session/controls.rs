//! Controllers, fingers and words from one end to the other.

use std::time::{Duration, Instant};

use anyhow::Result;
use hearth_stream::{
    Codec, ControllerKind, ControllerState, EXPIRY, Family, Finger, GuestEvent, HostEvent, Touches,
    button,
};

use crate::network::{Meeting, Pair, Way};

const SECOND: Duration = Duration::from_secs(1);
const KIND: ControllerKind = ControllerKind {
    family: Family::PlayStation,
    vibrates: true,
};

fn pair(down: Way, up: Way) -> Result<Pair> {
    let mut pair = Meeting::new(Codec::H264)?.pair(Instant::now(), down, up)?;
    pair.run_for(SECOND / 2);
    Ok(pair)
}

fn holding(buttons: u16) -> ControllerState {
    ControllerState {
        buttons,
        left_stick: (-32768, 32767),
        right_stick: (1, -1),
        left_trigger: 255,
        right_trigger: 7,
    }
}

/// What came of controllers and fingers, and not of the connection.
fn played(pair: &mut Pair) -> Vec<HostEvent> {
    let mut events = pair.host_events();
    events.retain(|event| {
        !matches!(
            event,
            HostEvent::Connected | HostEvent::NeedsWhole | HostEvent::Link(_)
        )
    });
    events
}

#[test]
fn all_that_is_said_arrives_as_it_is() -> Result<()> {
    let mut pair = pair(Way::new(), Way::new())?;
    let state = holding(button::SOUTH | button::RIGHT);
    let fingers = [
        Finger {
            number: 0,
            x: 65535,
            y: 0,
        },
        Finger {
            number: 9,
            x: 300,
            y: 40000,
        },
    ];
    let touches = Touches::new(&fingers).unwrap_or_default();
    pair.guest(|guest, now| {
        guest.connect(now, 0, KIND);
        guest.connect(now, 3, KIND);
    });
    pair.run_for(SECOND / 10);
    pair.guest(|guest, now| guest.hold(now, 3, state));
    pair.run_for(SECOND / 10);
    pair.guest(|guest, now| guest.touch(now, touches));
    pair.run_for(SECOND / 10);
    pair.guest(|guest, now| {
        guest.home(now, Some(3), true);
        guest.home(now, None, false);
        guest.pause(now);
        guest.resume(now);
        guest.disconnect(now, 3);
    });
    pair.run_for(SECOND / 10);
    assert_eq!(
        played(&mut pair),
        [
            HostEvent::ControllerConnected(0, KIND),
            HostEvent::ControllerConnected(3, KIND),
            HostEvent::Controller(3, state),
            HostEvent::Touches(touches),
            HostEvent::Home {
                controller: Some(3),
                down: true
            },
            HostEvent::Home {
                controller: None,
                down: false
            },
            HostEvent::Pause,
            HostEvent::Resume,
            HostEvent::ControllerGone(3),
        ]
    );
    pair.guest_events();
    pair.host(|host, now| {
        host.vibrate(now, 0, 65535, 300);
        host.vibrate(now, 3, 1, 1);
        host.pause(now);
        host.resume(now);
        host.weak(now, true);
        host.weak(now, false);
    });
    pair.run_for(SECOND / 10);
    let vibrate = GuestEvent::Vibrate {
        controller: 0,
        strong: 65535,
        weak: 300,
    };
    assert_eq!(
        pair.guest_events(),
        [
            vibrate,
            GuestEvent::Pause,
            GuestEvent::Resume,
            GuestEvent::Weak(true),
            GuestEvent::Weak(false),
        ]
    );
    Ok(())
}

/// Presses a button for 110 ms, 100 times, and gives how late the console knew of each change.
#[test]
fn a_press_is_seen_in_spite_of_losses() -> Result<()> {
    let mut pair = pair(Way::poor(5), Way::poor(5))?;
    pair.guest(|guest, now| guest.connect(now, 0, KIND));
    pair.run_for(4 * SECOND);
    played(&mut pair);
    pair.host.events.clear();
    let mut late = Vec::new();
    for change in 0..200 {
        let state = holding(if change % 2 == 0 { button::EAST } else { 0 });
        let changed = pair.now;
        pair.guest(|guest, now| guest.hold(now, 0, state));
        pair.run_for(Duration::from_millis(110));
        let seen = pair.host.events.drain(..).find_map(|(at, event)| {
            (event == HostEvent::Controller(0, state)).then_some(at - changed)
        });
        late.extend(seen);
    }
    late.sort();
    println!(
        "{} changes of 200 seen; {:?} late, 95 of 100 below {:?}, all below {:?}",
        late.len(),
        late[late.len() / 2],
        late[late.len() * 95 / 100],
        late[late.len() - 1]
    );
    assert_eq!(late.len(), 200);
    assert!(late[100] < Duration::from_millis(10));
    assert!(late[190] < Duration::from_millis(40));
    Ok(())
}

#[test]
fn a_player_that_is_cut_off_holds_nothing() -> Result<()> {
    let cut = Way::cut(3 * SECOND..5 * SECOND);
    let mut pair = pair(cut.clone(), cut)?;
    let state = holding(button::WEST);
    pair.guest(|guest, now| {
        guest.connect(now, 1, KIND);
        guest.hold(now, 1, state);
    });
    // Until the cut has lasted for as long as a state counts.
    pair.run_for(SECOND * 5 / 2 + EXPIRY + SECOND / 10);
    assert_eq!(
        played(&mut pair),
        [
            HostEvent::ControllerConnected(1, KIND),
            HostEvent::Controller(1, state),
            HostEvent::Controller(1, ControllerState::default()),
        ]
    );
    let back = pair.now + (5 * SECOND - (SECOND * 3 + EXPIRY + SECOND / 10));
    pair.host.events.clear();
    pair.run(back + SECOND);
    let held = |(at, event): &(Instant, HostEvent)| {
        (*event == HostEvent::Controller(1, state)).then_some(*at)
    };
    let again = pair.host.events.iter().find_map(held);
    println!("held again {:?} after the cut", again.map(|at| at - back));
    assert!(again.is_some_and(|at| at - back < Duration::from_millis(300)));
    Ok(())
}
