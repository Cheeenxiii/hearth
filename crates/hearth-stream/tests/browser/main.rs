//! A game in a real browser: Chromium, that Playwright drives. It needs `node` and Playwright,
//! so it runs by name: `cargo test -p hearth-stream --test browser`.

#[expect(
    dead_code,
    reason = "a browser needs no decoder, and here the rate stays"
)]
#[path = "../session/encoder.rs"]
mod encoder;

use std::io::{BufRead, BufReader, Lines, Write};
use std::net::{IpAddr, UdpSocket};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, ensure};
use hearth_stream::{
    Codec, ControllerKind, ControllerState, End, Family, Finger, Fingerprint, Host, HostEvent,
    HostSettings, Identity, Rates, Reason, Running, Sockets, Sound, Touches, button,
};
use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P256_SHA256};
use serde_json::{Value, json};

use encoder::{Game, PERIOD};

const RATES: Rates = Rates {
    floor: 1_000_000,
    start: 3_000_000,
    ceiling: 8_000_000,
};
/// Between two packets of the sound.
const SOUND: Duration = Duration::from_millis(10);

/// The page, open in the browser.
struct Browser {
    process: Child,
    asks: ChildStdin,
    answers: Lines<BufReader<ChildStdout>>,
}

impl Browser {
    fn open() -> Result<Self> {
        let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/browser");
        let mut process = Command::new("node")
            .args([
                format!("{directory}/drive.mjs"),
                format!("{directory}/page.html"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("node does not start")?;
        let asks = process.stdin.take().context("no input")?;
        let answers = process.stdout.take().context("no output")?;
        let mut browser = Self {
            process,
            asks,
            answers: BufReader::new(answers).lines(),
        };
        println!("Chromium {}", browser.answer()?);
        Ok(browser)
    }

    fn answer(&mut self) -> Result<Value> {
        let line = self.answers.next().context("the browser is gone")??;
        Ok(serde_json::from_str(&line)?)
    }

    fn ask(&mut self, expression: &str) -> Result<Value> {
        writeln!(self.asks, "{expression}")?;
        self.answer()
    }

    fn close(mut self) -> Result<()> {
        drop(self.asks);
        self.process.wait()?;
        Ok(())
    }
}

struct Console {
    host: Running<Host>,
    events: mpsc::Receiver<HostEvent>,
    ended: mpsc::Receiver<Instant>,
}

impl Console {
    /// Answers the page, which hides its address behind a name, or does not tell it at all.
    fn answer(browser: &mut Browser, named: bool) -> Result<Self> {
        let offer = browser.ask(&format!("game.offer({named})"))?;
        let offer = offer.as_str().context("no offer")?;
        let candidates: Vec<_> = offer.lines().filter(|l| l.contains("candidate:")).collect();
        println!("{candidates:?}");
        ensure!(
            candidates.iter().all(|line| line.contains(".local "))
                && named != candidates.is_empty(),
            "the browser does not hide its address so"
        );

        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?;
        let certificate = CertificateParams::new(["hearth".to_owned()])?.self_signed(&key)?;
        let identity = Identity::new(certificate.der().to_vec(), key.serialize_der())?;
        let sockets = Sockets::bind(&[own_address()?])?;
        let settings = HostSettings {
            identity: &identity,
            device: fingerprint(offer)?,
            addresses: &sockets.addresses(),
            codec: Codec::H264,
            rates: RATES,
        };
        let (host, answer) = Host::answer(Instant::now(), &settings, offer)?;
        let (tell, events) = mpsc::channel();
        let (end, ended) = mpsc::channel();
        let host = Running::start(
            host,
            sockets,
            move |event| {
                let _ = tell.send(event);
            },
            move |_| {
                let _ = end.send(Instant::now());
            },
        )?;
        browser.ask(&format!("game.answer({})", json!(answer)))?;
        let first = events.recv_timeout(Duration::from_secs(10))?;
        ensure!(first == HostEvent::Connected, "{first:?}");
        Ok(Self {
            host,
            events,
            ended,
        })
    }

    /// Shows a game for `time`, and gives what the page did meanwhile.
    fn play(
        &self,
        game: &mut Game,
        sounds: &[Arc<[u8]>],
        time: Duration,
    ) -> Result<Vec<HostEvent>> {
        let mut played = Vec::new();
        let mut whole = true;
        let start = Instant::now();
        let origin = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?;
        let (mut pictures, mut packets) = (0, 0);
        while start.elapsed() < time {
            let picture_due = start + PERIOD * pictures;
            let sound_due = start + SOUND * packets;
            let due = picture_due.min(sound_due);
            thread::sleep(due.saturating_duration_since(Instant::now()));
            if sound_due <= picture_due {
                let sound = Sound {
                    data: sounds[packets as usize % sounds.len()].clone(),
                    time: origin + SOUND * packets,
                };
                self.host.ask(move |host, now| host.sound(now, &sound));
                packets += 1;
                continue;
            }
            let picture = game.picture(origin + start.elapsed(), std::mem::take(&mut whole))?;
            self.host.ask(move |host, now| host.picture(now, &picture));
            pictures += 1;
            for event in self.events.try_iter() {
                match event {
                    HostEvent::NeedsWhole => whole = true,
                    HostEvent::Link(_) => {}
                    event => played.push(event),
                }
            }
        }
        Ok(played)
    }
}

/// The address of this machine that a browser finds too. Nothing is sent.
fn own_address() -> Result<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.connect("192.0.2.1:9")?;
    Ok(socket.local_addr()?.ip())
}

/// The fingerprint that the page names, which a pairing would have kept.
fn fingerprint(offer: &str) -> Result<Fingerprint> {
    let line = offer
        .lines()
        .find_map(|line| line.strip_prefix("a=fingerprint:sha-256 "));
    let bytes = line.context("no fingerprint")?.split(':');
    let bytes: Vec<_> = bytes
        .map(|byte| u8::from_str_radix(byte, 16))
        .collect::<Result<_, _>>()?;
    let bytes = bytes.try_into().ok().context("not a SHA-256")?;
    Ok(Fingerprint(bytes))
}

/// The packets of an Ogg file, without its two headers: 440 Hz on the left, 1000 on the right.
fn sounds() -> Vec<Arc<[u8]>> {
    let mut file: &[u8] = include_bytes!("tone.opus");
    let (mut packets, mut packet) = (Vec::new(), Vec::new());
    while file.len() > 27 {
        let count = usize::from(file[26]);
        let (lengths, mut body) = file[27..].split_at(count);
        for &length in lengths {
            let (part, rest) = body.split_at(length.into());
            packet.extend(part);
            body = rest;
            if length < 255 {
                packets.push(Arc::from(std::mem::take(&mut packet)));
            }
        }
        file = body;
    }
    packets.split_off(2)
}

#[test]
fn a_browser_shows_the_game_and_plays_it() -> Result<()> {
    let sounds = sounds();
    let mut game = Game::new(RATES.start)?;
    let mut browser = Browser::open()?;
    let console = Console::answer(&mut browser, true)?;

    console.play(&mut game, &sounds, Duration::from_secs(1))?;
    browser.ask("game.listen()")?;
    console.play(&mut game, &sounds, Duration::from_secs(3))?;
    browser.ask("game.times = []")?;
    browser.ask("game.connect()")?;
    browser.ask("game.hold(0x0401, -300)")?;
    browser.ask("game.touch([[0, 65535, 1], [3, 5, 40000]])")?;
    let mut played = console.play(&mut game, &sounds, Duration::from_millis(500))?;
    console.host.ask(|host, now| {
        host.vibrate(now, 0, 0x1234, 0xffff);
        host.pause(now);
        host.weak(now, false);
    });
    browser.ask("game.hold(0, 0)")?;
    browser.ask("game.touch([])")?;
    browser.ask("game.home()")?;
    browser.ask("game.pause()")?;
    played.extend(console.play(&mut game, &sounds, Duration::from_secs(4))?);

    let tones = browser.ask("game.tones()")?;
    let report = browser.ask("game.report()")?;
    println!("{report:#}\ntones {tones}");
    let times = browser.ask("game.times")?;
    let times = times.as_array().context("no times")?;
    for what in ["received", "presented", "shown"] {
        let mut late: Vec<_> = times
            .iter()
            .filter_map(|time| time[what].as_f64())
            .collect();
        late.sort_by(f64::total_cmp);
        println!(
            "{what}: {} pictures, {:.1} ms late, 95 of 100 below {:.1} ms",
            late.len(),
            late[late.len() / 2],
            late[late.len() * 95 / 100]
        );
    }

    let kind = ControllerKind {
        family: Family::PlayStation,
        vibrates: true,
    };
    let held = ControllerState {
        buttons: button::SOUTH | button::UP,
        left_stick: (-300, 0),
        ..ControllerState::default()
    };
    let fingers = [(0, 65535, 1), (3, 5, 40000)].map(|(number, x, y)| Finger { number, x, y });
    let touches = Touches::new(&fingers).context("too many fingers")?;
    for expected in [
        HostEvent::ControllerConnected(0, kind),
        HostEvent::Controller(0, held),
        HostEvent::Touches(touches),
        HostEvent::Controller(0, ControllerState::default()),
        HostEvent::Touches(Touches::default()),
        HostEvent::Home {
            controller: Some(0),
            down: true,
        },
        HostEvent::Home {
            controller: None,
            down: false,
        },
        HostEvent::Pause,
    ] {
        ensure!(played.contains(&expected), "{expected:?} did not come");
    }

    ensure!(times.len() > 200, "only {} pictures", times.len());
    let heard: Vec<f64> = serde_json::from_value(tones)?;
    ensure!((heard[0] - 440.0).abs() < 10.0 && (heard[1] - 1000.0).abs() < 10.0);

    let end = console.host.leave(Reason::GameEnded);
    ensure!(end == End::Left);
    let heard = browser.ask("game.heard")?;
    ensure!(
        heard == json!([[6, 0, 0x12, 0x34, 0xff, 0xff], [4], [8, 1]]),
        "it heard {heard}"
    );
    browser.close()
}

#[test]
fn a_page_that_closes_says_goodbye_and_one_that_dies_is_missed() -> Result<()> {
    let mut game = Game::new(RATES.start)?;
    let second = Duration::from_secs(1);
    let mut browser = Browser::open()?;
    let console = Console::answer(&mut browser, false)?;
    console.play(&mut game, &sounds(), second)?;
    browser.ask("leave")?;
    ensure!(console.host.wait() == End::Goodbye(Reason::Left));
    browser.close()?;

    let mut browser = Browser::open()?;
    let console = Console::answer(&mut browser, false)?;
    console.play(&mut game, &sounds(), second)?;
    let killed = Instant::now();
    browser.process.kill()?;
    let end = console.host.wait();
    let missed = console.ended.recv()? - killed;
    println!("{end:?} after {missed:?}");
    browser.process.wait()?;
    ensure!(end == End::Silent);
    Ok(())
}
