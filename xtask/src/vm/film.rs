//! What the outputs show while the console starts and powers off, picture by picture.
//!
//! The film is taken on a QMP connection of its own. What shows for less time than a round
//! of the outputs takes can be missed. What the firmware and the kernel show before the
//! compositor's first picture is kept, not checked.

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle, sleep};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::json;

use super::output::{Output, lit_by_shell};
use super::picture::{Picture, Shown};
use super::qemu;
use super::qmp::{self, Qmp};

const INTERVAL: Duration = Duration::from_millis(20);

/// Longest time that QEMU takes to open its sockets.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A picture of an output, unlike the one before it on that output.
struct Frame {
    head: usize,
    shown: Shown,
    /// Whether the power key was held by then.
    powering_off: bool,
    path: PathBuf,
}

/// The film being taken, of every output that the shell lights.
pub struct Film {
    powering_off: Arc<AtomicBool>,
    camera: JoinHandle<Result<Vec<Frame>>>,
}

impl Film {
    /// Films into the empty directory `dir`, from when QEMU listens on `socket` until it
    /// ends.
    pub fn start(socket: PathBuf, outputs: &[Output], dir: &Path) -> Self {
        let powering_off = Arc::new(AtomicBool::new(false));
        let heads = outputs
            .iter()
            .enumerate()
            .filter(|(_, output)| lit_by_shell(outputs, output))
            .map(|(head, output)| (head, output.clone()))
            .collect();
        let camera = Camera {
            heads,
            dir: dir.to_owned(),
            started: Instant::now(),
            powering_off: powering_off.clone(),
        };
        Self {
            powering_off,
            camera: thread::spawn(move || camera.film(connect(&socket)?)),
        }
    }

    /// The power key is about to be held.
    pub fn power_off(&self) {
        self.powering_off.store(true, Ordering::SeqCst);
    }

    /// Once QEMU has ended, fails unless the film shows a start and a power-off without a
    /// seam.
    pub fn check(self, outputs: &[Output]) -> Result<()> {
        let frames = self
            .camera
            .join()
            .map_err(|_| anyhow!("the camera panicked"))?
            .context("the outputs could not be filmed")?;
        for (head, output) in outputs.iter().enumerate() {
            if lit_by_shell(outputs, output) {
                let frames: Vec<&Frame> = frames.iter().filter(|f| f.head == head).collect();
                check(&frames).with_context(|| format!("the film of {}", output.connector))?;
            }
        }
        Ok(())
    }
}

fn connect(socket: &Path) -> Result<Qmp> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    loop {
        match Qmp::connect(socket) {
            Err(_) if Instant::now() < deadline => sleep(INTERVAL),
            connected => return connected,
        }
    }
}

struct Camera {
    /// The outputs filmed, with their head on the GPU.
    heads: Vec<(usize, Output)>,
    dir: PathBuf,
    started: Instant,
    powering_off: Arc<AtomicBool>,
}

impl Camera {
    fn film(self, mut qmp: Qmp) -> Result<Vec<Frame>> {
        let dump = self.dir.join("dump.ppm");
        let mut frames = Vec::new();
        let mut last: Vec<Option<Picture>> = self.heads.iter().map(|_| None).collect();
        loop {
            for ((head, output), last) in self.heads.iter().zip(&mut last) {
                let powering_off = self.powering_off.load(Ordering::SeqCst);
                let arguments = json!({
                    "filename": dump.display().to_string(),
                    "device": qemu::GPU_ID,
                    "head": head,
                });
                match qmp.execute("screendump", Some(arguments)) {
                    Err(err) if powering_off && qmp::is_closed(&err) => {
                        // The last dump may be missing or cut short.
                        let _ = fs::remove_file(&dump);
                        return Ok(frames);
                    }
                    result => result?,
                };
                let picture = Picture::read_ppm(&dump, output)?;
                if last.as_ref().is_some_and(|last| picture.looks_like(last)) {
                    continue;
                }
                let name = format!(
                    "{}-{:06}ms.png",
                    output.connector,
                    self.started.elapsed().as_millis()
                );
                let path = self.dir.join(name);
                picture.write_png(BufWriter::new(File::create(&path)?))?;
                frames.push(Frame {
                    head: *head,
                    shown: picture.shown(),
                    powering_off,
                    path,
                });
                *last = Some(picture);
            }
            sleep(INTERVAL);
        }
    }
}

/// Checks the film of one output.
///
/// The firmware shows what it likes. From the compositor's first picture, its background,
/// the output shows nothing but the background, then the boot scene unless the first screen
/// is ready before it, then screens. Once the power key is held, it shows screens, then the
/// boot scene, then nothing.
fn check(frames: &[&Frame]) -> Result<()> {
    let first = frames
        .iter()
        .position(|frame| frame.shown == Shown::Background)
        .context("the compositor's background is missing")?;
    let (start, end): (Vec<_>, Vec<_>) = frames[first..]
        .iter()
        .partition(|frame| !frame.powering_off);
    in_order(
        &start,
        &[Shown::Background, Shown::BootScene, Shown::Screen],
    )
    .context("at the start")?;
    ensure!(
        start
            .last()
            .is_some_and(|frame| frame.shown == Shown::Screen),
        "no screen shows at the end of the start"
    );
    in_order(&end, &[Shown::Screen, Shown::BootScene, Shown::Nothing])
        .context("at the power-off")?;
    ensure!(
        end.iter().any(|frame| frame.shown == Shown::BootScene),
        "the boot scene does not show at the power-off"
    );
    Ok(())
}

/// Fails unless `frames` show only the contents of `order`, in that order.
fn in_order(frames: &[&Frame], order: &[Shown]) -> Result<()> {
    let mut reached = 0;
    for frame in frames {
        match order[reached..]
            .iter()
            .position(|&shown| shown == frame.shown)
        {
            Some(ahead) => reached += ahead,
            None => bail!(
                "{:?} shows after {:?}, see {}",
                frame.shown,
                order[reached],
                frame.path.display()
            ),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the film of `start`, then of `end` with the power key held, passes.
    fn passes(start: &[Shown], end: &[Shown]) -> bool {
        let frame = |powering_off| {
            move |&shown: &Shown| Frame {
                head: 0,
                shown,
                powering_off,
                path: PathBuf::new(),
            }
        };
        let frames: Vec<Frame> = start
            .iter()
            .map(frame(false))
            .chain(end.iter().map(frame(true)))
            .collect();
        check(&frames.iter().collect::<Vec<_>>()).is_ok()
    }

    #[test]
    fn a_film_without_a_seam_passes() {
        use Shown::{Background, BootScene, Nothing, Screen};
        let start = [Screen, Nothing, Background, BootScene, Screen, Screen];
        let end = [Screen, BootScene, Nothing];
        assert!(passes(&start, &end));
        assert!(passes(&[Background, Screen], &end));
        assert!(passes(&start, &[BootScene]));
    }

    #[test]
    fn a_seam_fails() {
        use Shown::{Background, BootScene, Nothing, Screen};
        let start = [Background, BootScene, Screen];
        let end = [Screen, BootScene, Nothing];
        for start in [
            &[Screen][..],
            &[Background, BootScene],
            &[Background, Nothing, Screen],
            &[Background, Screen, BootScene, Screen],
            &[Background, BootScene, Background, Screen],
        ] {
            assert!(!passes(start, &end), "{start:?}");
        }
        for end in [
            &[][..],
            &[Nothing],
            &[Screen, Nothing, BootScene],
            &[BootScene, Screen],
            &[BootScene, Nothing, Screen],
            &[Background, BootScene],
        ] {
            assert!(!passes(&start, end), "{end:?}");
        }
    }
}
