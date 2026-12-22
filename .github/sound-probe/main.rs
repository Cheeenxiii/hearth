#![allow(dead_code)]
#[path = "/__w/hearth/hearth/crates/hearth-emu/src/audio.rs"]
mod audio;
#[path = "/__w/hearth/hearth/crates/hearth-emu/src/pacing.rs"]
mod pacing;
use std::time::{Duration, Instant};
fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();
    let secs: u64 = std::env::args().nth(1).map_or(12, |s| s.parse().unwrap());
    let mut a = audio::Audio::connect("hearth-emu", 32768.0)?;
    let t0 = Instant::now();
    let (mut n, mut f) = (0u64, 0u64);
    while t0.elapsed() < Duration::from_secs(secs) {
        f += 1;
        let want = (f as f64 * 32768.0 / 60.0) as u64;
        let mut v = vec![];
        while n < want {
            let s = if n * 880 / 32768 % 2 == 1 { 9000 } else { 0 };
            v.push(s);
            v.push(s);
            n += 1;
        }
        a.push(&v);
        std::thread::sleep((t0 + Duration::from_secs_f64(f as f64 / 60.0)).saturating_duration_since(Instant::now()));
    }
    eprintln!("PROBE frames {f}");
    Ok(())
}
