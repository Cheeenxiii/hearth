//! A time server an hour ahead of the console, so that a clock which follows it shows it.

use std::net::UdpSocket;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

pub const AHEAD: Duration = Duration::from_secs(60 * 60);

/// Between the first days of NTP, in 1900, and of Unix.
const NTP_TO_UNIX: Duration = Duration::from_secs(2_208_988_800);
/// The size of a message, and where its fields are (RFC 5905, section 7.3).
const SIZE: usize = 48;
const STRATUM: usize = 1;
const REFERENCE: usize = 16;
const ORIGIN: usize = 24;
const RECEIVED: usize = 32;
const SENT: usize = 40;
/// Version 4, from a server.
const ANSWER: u8 = 4 << 3 | 4;

/// Answers for as long as the process lives. The clock of the server, on the same machine,
/// does not move with the console's.
pub fn serve() -> Result<()> {
    let socket = UdpSocket::bind(("0.0.0.0", 123)).context("the port of NTP")?;
    let start = Instant::now();
    let at_start = SystemTime::now().duration_since(UNIX_EPOCH)? + NTP_TO_UNIX + AHEAD;
    let mut question = [0; SIZE];
    loop {
        let (size, console) = socket.recv_from(&mut question)?;
        if size < SIZE {
            continue;
        }
        let now = timestamp(at_start + start.elapsed());
        let mut answer = [0; SIZE];
        answer[0] = ANSWER;
        answer[STRATUM] = 1;
        answer[ORIGIN..RECEIVED].copy_from_slice(&question[SENT..]);
        for field in [REFERENCE, RECEIVED, SENT] {
            answer[field..field + now.len()].copy_from_slice(&now);
        }
        socket.send_to(&answer, console)?;
    }
}

/// Seconds, of which the era keeps 32 bits, then their fraction.
fn timestamp(time: Duration) -> [u8; 8] {
    let fraction = (u64::from(time.subsec_nanos()) << 32) / 1_000_000_000;
    ((time.as_secs() << 32) | fraction).to_be_bytes()
}
