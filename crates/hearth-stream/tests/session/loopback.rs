//! Sessions on their threads, over the sockets of the system.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use hearth_stream::{
    Codec, ControllerKind, ControllerState, End, Family, Guest, GuestEvent, Host, HostEvent,
    Reason, Running, Sockets, button,
};

use crate::encoder::{Game, PERIOD, Screen};
use crate::network::{Meeting, RATES};

const PATIENCE: Duration = Duration::from_secs(5);

struct Loopback {
    host: Running<Host>,
    guest: Running<Guest>,
    from_host: mpsc::Receiver<HostEvent>,
    from_guest: mpsc::Receiver<(Instant, GuestEvent)>,
    over: mpsc::Receiver<End>,
}

fn connect() -> Result<Loopback> {
    let meeting = Meeting::new(Codec::H264)?;
    let every = [1, 2].map(|last| IpAddr::V4(Ipv4Addr::new(127, 0, 0, last)));
    let (host_sockets, guest_sockets) = (Sockets::bind(&every)?, Sockets::bind(&every[..1])?);
    let now = Instant::now();
    let addresses = guest_sockets.addresses();
    let (mut guest, offer) = Guest::offer(now, &meeting.guest_settings(&addresses))?;
    let (host, answer) = meeting.answer_at(now, &offer, &host_sockets.addresses())?;
    guest.accept(now, &answer)?;

    let (to_host, from_host) = mpsc::channel();
    let (to_guest, from_guest) = mpsc::channel();
    let (tell, over) = mpsc::channel();
    let host = Running::start(
        host,
        host_sockets,
        move |event| drop(to_host.send(event)),
        |_| (),
    )?;
    let guest = Running::start(
        guest,
        guest_sockets,
        move |event| drop(to_guest.send((Instant::now(), event))),
        move |end| drop(tell.send(end.clone())),
    )?;
    let connected = from_host.recv_timeout(PATIENCE)?;
    ensure!(connected == HostEvent::Connected, "{connected:?}");
    Ok(Loopback {
        host,
        guest,
        from_host,
        from_guest,
        over,
    })
}

#[test]
fn a_game_is_shown_and_played_over_real_sockets() -> Result<()> {
    let pair = connect()?;
    let kind = ControllerKind {
        family: Family::Xbox,
        vibrates: false,
    };
    let held = ControllerState {
        buttons: button::START,
        ..ControllerState::default()
    };
    pair.guest.ask(move |guest, now| {
        guest.connect(now, 0, kind);
        guest.hold(now, 0, held);
    });

    let (mut game, mut screen) = (Game::new(RATES.start)?, Screen::new()?);
    let start = Instant::now();
    let mut late = Vec::new();
    let mut whole = true;
    let mut played = Vec::new();
    for number in 0..180 {
        let due = start + PERIOD * number;
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        let picture = game.picture(start.elapsed(), std::mem::take(&mut whole))?;
        let sent = Instant::now();
        let same = picture.clone();
        pair.host.ask(move |host, now| host.picture(now, &same));
        // Each is seen before the next one is drawn.
        loop {
            let (came, event) = pair.from_guest.recv_timeout(PATIENCE)?;
            if let GuestEvent::Picture(seen) = event {
                assert_eq!(seen.data, picture.data);
                screen.show(&seen.data)?;
                late.push(came - sent);
                break;
            }
        }
        for event in pair.from_host.try_iter() {
            match event {
                HostEvent::NeedsWhole => whole = true,
                HostEvent::Link(_) => {}
                event => played.push(event),
            }
        }
    }
    late.sort();
    println!(
        "over the sockets of this machine: {:?} late, 99 of 100 below {:?}",
        late[late.len() / 2],
        late[late.len() * 99 / 100]
    );
    let expected = [
        HostEvent::ControllerConnected(0, kind),
        HostEvent::Controller(0, held),
    ];
    assert_eq!(played, expected);

    assert_eq!(pair.host.leave(Reason::Sleep), End::Left);
    let end = pair.over.recv_timeout(PATIENCE)?;
    assert_eq!(end, End::Goodbye(Reason::Sleep));
    Ok(())
}

#[test]
fn a_session_that_is_dropped_says_goodbye() -> Result<()> {
    let pair = connect()?;
    drop(pair.guest);
    assert_eq!(pair.host.wait(), End::Goodbye(Reason::Left));
    let end = pair.over.recv_timeout(PATIENCE);
    assert_eq!(end.context("it was not told")?, End::Left);
    Ok(())
}
