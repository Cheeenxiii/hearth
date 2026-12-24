//! The sound output in use, and the notice that it changed
//! (`docs/design/feedback.md`, "Volume").

/// The sound server passes by other outputs on its way to the one it chooses,
/// and a display reports its change and its sound apart: what holds after this
/// long is told.
pub const SETTLE_MS: u64 = 1_000;
/// A sound that moves to or from a display within this long of a change of the
/// displays moved with the picture.
const WITH_DISPLAYS_MS: u64 = 5_000;

/// Where the sound comes out.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SoundOutput {
    /// The console's own.
    Speakers,
    /// Those plugged in the console's jack.
    Headphones,
    /// A television or a monitor, by its name if it tells it.
    Display(Option<String>),
    /// Any other device, by its name.
    Device(String),
}

/// Follows the output in use until the player knows it.
#[derive(Debug, Clone, Default)]
pub(super) struct OutputChange {
    /// The one the player knows; none until the first.
    known: Option<SoundOutput>,
    /// The one in use since, and when it came.
    new: Option<(SoundOutput, u64)>,
    displays_changed_ms: Option<u64>,
}

impl OutputChange {
    pub(super) fn output(&mut self, output: SoundOutput, now_ms: u64) {
        self.new = (self.known.as_ref() != Some(&output)).then_some((output, now_ms));
    }

    pub(super) fn displays_changed(&mut self, now_ms: u64) {
        self.displays_changed_ms = Some(now_ms);
    }

    /// Outputs come and go as the console wakes, and are told only once they settle again.
    pub(super) fn woke(&mut self, now_ms: u64) {
        if let Some((_, since_ms)) = &mut self.new {
            *since_ms = now_ms;
        }
    }

    pub(super) fn next_deadline_ms(&self) -> Option<u64> {
        self.new.as_ref().map(|(_, since_ms)| since_ms + SETTLE_MS)
    }

    /// The output to tell the player about, once it is there to stay: not the
    /// first one, nor one that the notice about the displays implies.
    pub(super) fn tick(&mut self, now_ms: u64) -> Option<SoundOutput> {
        let (output, since_ms) = self
            .new
            .take_if(|(_, since_ms)| now_ms >= *since_ms + SETTLE_MS)?;
        let before = self.known.replace(output.clone())?;
        let on_display = |output: &SoundOutput| matches!(output, SoundOutput::Display(_));
        let with_displays = self
            .displays_changed_ms
            .is_some_and(|changed_ms| since_ms <= changed_ms + WITH_DISPLAYS_MS);
        let followed_picture = with_displays && (on_display(&output) || on_display(&before));
        (!followed_picture).then_some(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: SoundOutput = SoundOutput::Speakers;

    fn tv() -> SoundOutput {
        SoundOutput::Display(None)
    }

    /// Follows `START`, which the player knows.
    fn started() -> OutputChange {
        let mut change = OutputChange::default();
        change.output(START, 0);
        assert_eq!(change.tick(SETTLE_MS), None);
        change
    }

    #[test]
    fn the_output_is_told_once_it_is_there_to_stay() {
        let mut change = started();
        change.output(tv(), 10_000);
        change.output(SoundOutput::Headphones, 10_100);
        assert_eq!(change.next_deadline_ms(), Some(10_100 + SETTLE_MS));
        assert_eq!(change.tick(10_099 + SETTLE_MS), None);
        let told = change.tick(10_100 + SETTLE_MS);
        assert_eq!(told, Some(SoundOutput::Headphones));
        assert_eq!(change.next_deadline_ms(), None);
    }

    #[test]
    fn an_output_that_comes_back_at_once_is_not_told() {
        let mut change = started();
        change.output(SoundOutput::Headphones, 10_000);
        change.output(START, 10_100);
        assert_eq!(change.next_deadline_ms(), None);
    }

    #[test]
    fn the_sound_that_follows_the_picture_is_not_told() {
        // Whichever is reported first.
        for (sound_ms, picture_ms) in [(10_000, 10_500), (10_500, 10_000)] {
            let mut change = started();
            change.output(tv(), sound_ms);
            change.displays_changed(picture_ms);
            assert_eq!(change.tick(20_000), None);
            change.output(START, 30_000);
            assert_eq!(change.tick(40_000), Some(START), "long after");
        }
        let mut change = started();
        change.displays_changed(10_000);
        change.output(SoundOutput::Headphones, 10_000);
        assert_eq!(change.tick(20_000), Some(SoundOutput::Headphones));
    }
}
