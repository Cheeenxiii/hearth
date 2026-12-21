//! Dynamic rate control: keeps the playout buffer near its target fill.

/// Largest deviation from the nominal resampling ratio, in either direction.
/// Small enough to be inaudible as a pitch change, large enough to absorb the
/// clock difference between the wall-clock-paced core and the audio device.
pub const MAX_DEVIATION: f64 = 0.005;

/// Weight of each new fill measurement in the smoothed fill. The measurement
/// is a sawtooth (the device drains in quanta), which must not reach the ratio.
const SMOOTHING: f64 = 0.02;

/// Proportional controller from buffer fill to a relative resampling ratio.
#[derive(Debug)]
pub struct RateController {
    target: f64,
    smoothed: f64,
}

impl RateController {
    /// A controller that steers the fill towards `target_frames`.
    pub fn new(target_frames: usize) -> RateController {
        let target = target_frames as f64;
        RateController {
            target,
            smoothed: target,
        }
    }

    /// Takes the current fill and returns the factor to apply to the nominal
    /// output/input ratio: above 1 when the buffer runs low (more output per
    /// input), below 1 when it runs high. Full deviation is reached when the
    /// smoothed fill is a quarter of the target away from it, which makes the
    /// fill settle with a time constant of about 4 s.
    pub fn update(&mut self, fill_frames: usize) -> f64 {
        self.smoothed += SMOOTHING * (fill_frames as f64 - self.smoothed);
        let error = (self.target - self.smoothed) / (0.25 * self.target);
        1.0 + MAX_DEVIATION * error.clamp(-1.0, 1.0)
    }

    /// Forgets the measured fill, as after the buffer was discarded.
    pub fn reset(&mut self) {
        self.smoothed = self.target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_at_target() {
        let mut controller = RateController::new(4000);
        assert!((controller.update(4000) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn low_fill_speeds_up_and_high_fill_slows_down() {
        let mut low = RateController::new(4000);
        let mut high = RateController::new(4000);
        let mut low_ratio = 1.0;
        let mut high_ratio = 1.0;
        for _ in 0..200 {
            low_ratio = low.update(500);
            high_ratio = high.update(7500);
        }
        assert!(low_ratio > 1.0);
        assert!(high_ratio < 1.0);
    }

    #[test]
    fn deviation_is_clamped() {
        let mut controller = RateController::new(4000);
        let mut ratio = 1.0;
        for _ in 0..1000 {
            ratio = controller.update(0);
        }
        assert!((ratio - (1.0 + MAX_DEVIATION)).abs() < 1e-12);
        for _ in 0..1000 {
            ratio = controller.update(1_000_000);
        }
        assert!((ratio - (1.0 - MAX_DEVIATION)).abs() < 1e-12);
    }

    #[test]
    fn sawtooth_around_target_stays_near_neutral() {
        let mut controller = RateController::new(4000);
        let mut worst: f64 = 0.0;
        for i in 0..2000 {
            let fill = if i % 2 == 0 { 3500 } else { 4500 };
            worst = worst.max((controller.update(fill) - 1.0).abs());
        }
        assert!(worst < MAX_DEVIATION * 0.1);
    }

    #[test]
    fn reset_returns_to_neutral() {
        let mut controller = RateController::new(4000);
        for _ in 0..100 {
            controller.update(0);
        }
        controller.reset();
        assert!((controller.update(4000) - 1.0).abs() < 1e-12);
    }
}
