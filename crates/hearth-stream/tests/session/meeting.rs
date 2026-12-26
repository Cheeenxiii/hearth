//! How a session starts and ends, and what it does with an end that breaks the rules.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use hearth_stream::{
    ARRIVAL, CONTROLS, Codec, End, Error, Guest, GuestEvent, HostEvent, Identity, PROTOCOL, Reason,
    SILENCE, Session, WORDS,
};

use crate::network::{Certified, Dice, GUEST, Meeting, Pair, Way};
use crate::stray::{Channel, Stray, StrayEvent};

const SECOND: Duration = Duration::from_secs(1);

fn pair(meeting: &Meeting) -> Result<Pair> {
    meeting.pair(Instant::now(), Way::new(), Way::new())
}

/// How both ends see the end, once it came.
fn ends<G: Session>(pair: &Pair<G>) -> (Option<&End>, Option<&End>) {
    (
        pair.host.over.as_ref().map(|(_, end)| end),
        pair.guest.over.as_ref().map(|(_, end)| end),
    )
}

#[test]
fn a_session_without_pictures_lasts() -> Result<()> {
    let mut pair = pair(&Meeting::new(Codec::H264)?)?;
    pair.run_for(SECOND);
    assert_eq!(
        pair.host_events().first(),
        Some(&HostEvent::Connected),
        "the device is there"
    );
    assert_eq!(pair.guest_events(), [GuestEvent::Connected]);
    pair.run_for(60 * SECOND);
    assert_eq!(ends(&pair), (None, None));
    Ok(())
}

#[test]
fn a_goodbye_is_heard_at_once() -> Result<()> {
    let meeting = Meeting::new(Codec::H264)?;
    let mut left = pair(&meeting)?;
    left.run_for(SECOND);
    left.host(|host, now| host.leave(now, Reason::GameEnded));
    left.run_for(SECOND);
    let gone = End::Goodbye(Reason::GameEnded);
    assert_eq!(ends(&left), (Some(&End::Left), Some(&gone)));

    let mut left = pair(&meeting)?;
    left.run_for(SECOND);
    let said = left.now;
    left.guest(|guest, now| guest.leave(now, Reason::Left));
    left.run_for(SECOND);
    let gone = End::Goodbye(Reason::Left);
    assert_eq!(ends(&left), (Some(&gone), Some(&End::Left)));
    let (at, _) = left.host.over.context("the host goes on")?;
    assert!(at - said < Duration::from_millis(150));
    Ok(())
}

#[test]
fn a_device_that_does_not_come_is_given_up() -> Result<()> {
    let meeting = Meeting::new(Codec::H264)?;
    let nothing = || Way::cut(Duration::ZERO..60 * SECOND);
    let mut pair = meeting.pair(Instant::now(), nothing(), nothing())?;
    pair.run_for(ARRIVAL + SECOND);
    assert_eq!(ends(&pair), (Some(&End::NeverCame), Some(&End::NeverCame)));
    Ok(())
}

#[test]
fn a_stranger_is_refused() -> Result<()> {
    // The exchange names its true certificate: only the settings do not know it.
    let mut meeting = Meeting::new(Codec::H264)?;
    let known = meeting.host_expects;
    meeting.host_expects = Certified::new()?.identity()?.fingerprint();
    let mut strange = pair(&meeting)?;
    strange.run_for(ARRIVAL + SILENCE + SECOND);
    assert_eq!(ends(&strange).0, Some(&End::Stranger));
    assert!(strange.host.events.is_empty());

    meeting.host_expects = known;
    meeting.guest_expects = Certified::new()?.identity()?.fingerprint();
    let mut strange = pair(&meeting)?;
    strange.run_for(ARRIVAL + SILENCE + SECOND);
    assert_eq!(ends(&strange).1, Some(&End::Stranger));
    assert!(strange.guest.events.is_empty());
    Ok(())
}

const BOTH: [Channel; 2] = [(CONTROLS, PROTOCOL), (WORDS, PROTOCOL)];

/// A session with a device that opens `channels`, once they had the time to.
fn stray(channels: &[Channel]) -> Result<Pair<Stray>> {
    let own = Certified::new()?;
    let mut meeting = Meeting::new(Codec::H264)?;
    meeting.host_expects = own.identity()?.fingerprint();
    let start = Instant::now();
    let (mut guest, offer) = Stray::offer(start, &own, channels)?;
    let (host, answer) = meeting.answer(start, &offer)?;
    guest.accept(&answer)?;
    let mut pair = Pair::new(host, guest, start, Way::new(), Way::new());
    pair.run_for(SECOND);
    Ok(pair)
}

#[test]
fn channels_of_another_kind_are_refused() -> Result<()> {
    let other = [
        vec![(CONTROLS, "hearth-play-2"), (WORDS, "hearth-play-2")],
        vec![(CONTROLS, PROTOCOL), (WORDS, "")],
        vec![(CONTROLS, PROTOCOL), (WORDS, PROTOCOL), ("more", PROTOCOL)],
        vec![(CONTROLS, PROTOCOL), (CONTROLS, PROTOCOL)],
    ];
    for channels in other {
        let pair = stray(&channels)?;
        assert_eq!(ends(&pair).0, Some(&End::NotUnderstood), "{channels:?}");
    }
    let mut pair = stray(&[(WORDS, PROTOCOL)])?;
    assert_eq!(ends(&pair).0, None);
    pair.run_for(ARRIVAL);
    assert_eq!(ends(&pair).0, Some(&End::NotUnderstood));
    Ok(())
}

#[test]
fn a_message_that_makes_no_sense_ends_the_session() -> Result<()> {
    let state = |controller, buttons: u8| {
        let mut message = vec![1, controller, 0, 0, 0, 1, buttons, 0];
        message.extend([0; 10]);
        message
    };
    let messages: Vec<(&str, bool, Vec<u8>)> = vec![
        (WORDS, true, vec![99]),
        (WORDS, true, vec![4, 0]),
        (WORDS, true, vec![1, 4, 0, 0]),
        (WORDS, true, vec![1, 0, 9, 0]),
        (WORDS, true, vec![2, 0]),
        (WORDS, true, vec![6, 0, 0, 0, 0, 0]),
        (WORDS, true, vec![7, 1]),
        (WORDS, false, b"pause".to_vec()),
        (CONTROLS, true, vec![1, 0]),
        (CONTROLS, true, state(4, 0)),
        (CONTROLS, true, state(0, 0x40)),
        (CONTROLS, true, vec![2, 2, 0, 0, 0, 1, 0, 0, 0, 0, 0]),
        (CONTROLS, true, vec![2, 1, 0, 0, 0, 1, 10, 0, 0, 0, 0]),
        (CONTROLS, false, vec![2, 0, 0, 0, 0, 1]),
    ];
    for (label, binary, message) in messages {
        let mut pair = stray(&BOTH)?;
        assert_eq!(ends(&pair).0, None);
        say(&mut pair, label, binary, &message)?;
        pair.run_for(SECOND);
        let refused = Some(&End::NotUnderstood);
        assert_eq!(ends(&pair).0, refused, "{label}: {message:?}");
        let goodbye = StrayEvent::Said(vec![8, 6]);
        assert!(pair.guest_events().contains(&goodbye), "it is told why");
    }
    Ok(())
}

#[test]
fn a_flood_of_words_ends_the_session() -> Result<()> {
    let mut pair = stray(&BOTH)?;
    for _ in 0..300 {
        say(&mut pair, WORDS, true, &[4])?;
        pair.run_for(Duration::from_millis(1));
    }
    pair.run_for(SECOND);
    assert_eq!(ends(&pair).0, Some(&End::NotUnderstood));
    Ok(())
}

fn say(pair: &mut Pair<Stray>, label: &str, binary: bool, message: &[u8]) -> Result<()> {
    let open = pair.guest.events.iter().find_map(|(_, event)| match event {
        StrayEvent::Open(id, of) if of == label => Some(*id),
        _ => None,
    });
    let id = open.context("the channel is not open")?;
    let said = pair.guest(|guest, _| guest.say(id, binary, message));
    said.context("the session is over")??;
    Ok(())
}

#[test]
fn an_exchange_that_cannot_work_is_refused() -> Result<()> {
    let meeting = Meeting::new(Codec::H264)?;
    let start = Instant::now();
    let refused = |offer: &str| meeting.answer(start, offer).err();
    assert!(matches!(refused(""), Some(Error::Exchange(_))));
    let long = "a=x\r\n".repeat(20_000);
    assert!(matches!(refused(&long), Some(Error::Exchange(_))));

    // One that has no H.264 for a host that has nothing else.
    let other = Meeting::new(Codec::Av1)?;
    let (mut guest, offer) = Guest::offer(start, &other.guest_settings(&[GUEST.into()]))?;
    assert!(matches!(refused(&offer), Some(Error::Codec)));

    let (_, answer) = other.answer(start, &offer)?;
    assert!(guest.accept(start, &answer.replace("AV1", "VP8")).is_err());
    assert!(guest.accept(start, &answer).is_err(), "it had its answer");

    assert!(matches!(
        Identity::new(vec![1, 2, 3], vec![4, 5, 6]),
        Err(Error::Key)
    ));
    Ok(())
}

/// Whatever is made of the exchange and of the datagrams, nothing panics.
#[test]
fn changed_exchanges_are_answered_or_refused() -> Result<()> {
    let meeting = Meeting::new(Codec::H264)?;
    let start = Instant::now();
    let (_, offer) = Guest::offer(start, &meeting.guest_settings(&[GUEST.into()]))?;
    let mut dice = Dice(7);
    let mut answered = 0;
    for _ in 0..2000 {
        let mut lines: Vec<_> = offer.lines().map(str::to_owned).collect();
        for _ in 0..=dice.below(3) {
            let line = dice.below(lines.len() as u32) as usize;
            match dice.below(4) {
                0 => drop(lines.remove(line)),
                1 => lines.push(lines[line].clone()),
                2 => {
                    let other = dice.below(lines.len() as u32) as usize;
                    lines.swap(line, other);
                }
                _ => {
                    let digit = char::from(b'0' + dice.below(10) as u8);
                    let place = dice.below(lines[line].len() as u32 + 1) as usize;
                    lines[line].insert(place, digit);
                }
            }
        }
        let changed = lines.join("\r\n") + "\r\n";
        let Ok((mut host, _)) = meeting.answer(start, &changed) else {
            continue;
        };
        answered += 1;
        host.tick(start + SECOND);
        for _ in 0..100 {
            host.poll();
        }
    }
    assert!(answered > 100 && answered < 1900);
    Ok(())
}
