//! Controller recordings.
//!
//! A recording is text, one event per line: the milliseconds since the
//! previous line, an evdev code of the gamepad, and its value.
//!
//! ```text
//! # Press A for a tenth of a second.
//! 500 BTN_SOUTH 1
//! 100 BTN_SOUTH 0
//! # Push the left stick fully right and down at once.
//! 1000 ABS_X 32767
//! 0 ABS_Y 32767
//! ```
//!
//! Lines after a delay of 0 belong to the same report as the line before.
//! Blank lines and lines starting with `#` are ignored.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use evdev::{AbsoluteAxisCode, EventType, InputEvent, KeyCode};

use crate::xpad;

/// Events that reach the system in one report, after a delay.
#[derive(Debug, PartialEq)]
pub struct Step {
    pub delay: Duration,
    pub events: Vec<InputEvent>,
}

#[derive(Debug)]
pub struct Recording {
    steps: Vec<Step>,
}

impl Recording {
    pub fn parse(text: &str) -> Result<Self> {
        let mut steps: Vec<Step> = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (delay, event) = parse_line(line).with_context(|| format!("line {}", index + 1))?;
            match steps.last_mut() {
                Some(step) if delay.is_zero() => step.events.push(event),
                _ => steps.push(Step {
                    delay,
                    events: vec![event],
                }),
            }
        }
        if steps.is_empty() {
            bail!("the recording has no events");
        }
        Ok(Self { steps })
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
}

fn parse_line(line: &str) -> Result<(Duration, InputEvent)> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [delay, code, value] = fields[..] else {
        bail!("expected `<milliseconds> <code> <value>`, found {line:?}");
    };
    let delay = Duration::from_millis(delay.parse().context("delay")?);
    let value: i32 = value.parse().context("value")?;
    let event = if let Ok(button) = code.parse::<KeyCode>() {
        if !xpad::BUTTONS.iter().any(|(code, ..)| *code == button) {
            bail!("the gamepad has no button {code}");
        }
        if !matches!(value, 0 | 1) {
            bail!("button value {value} is not 0 or 1");
        }
        InputEvent::new(EventType::KEY.0, button.code(), value)
    } else if let Ok(axis) = code.parse::<AbsoluteAxisCode>() {
        let Some((min, max)) = xpad::axis_range(axis) else {
            bail!("the gamepad has no axis {code}");
        };
        if !(min..=max).contains(&value) {
            bail!("{code} value {value} is outside {min}..={max}");
        }
        InputEvent::new(EventType::ABSOLUTE.0, axis.0, value)
    } else {
        bail!("unknown code {code}");
    };
    Ok((delay, event))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_zero_delay_lines_into_one_report() {
        let recording = Recording::parse(
            "# comment\n\n500 BTN_SOUTH 1\n100 ABS_X 32767\n0 ABS_Y -32768\n100 BTN_SOUTH 0\n",
        )
        .unwrap_or_else(|error| panic!("{error:#}"));
        let steps = recording.steps();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].delay, Duration::from_millis(500));
        assert_eq!(
            steps[0].events,
            [InputEvent::new(
                EventType::KEY.0,
                KeyCode::BTN_SOUTH.code(),
                1
            )]
        );
        assert_eq!(
            steps[1].events,
            [
                InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_X.0, 32767),
                InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_Y.0, -32768),
            ]
        );
    }

    #[test]
    fn recordings_of_the_repository_parse() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/recordings");
        let entries = std::fs::read_dir(dir).unwrap_or_else(|error| panic!("{dir}: {error}"));
        for entry in entries {
            let path = entry.unwrap_or_else(|error| panic!("{error}")).path();
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            if let Err(error) = Recording::parse(&text) {
                panic!("{}: {error:#}", path.display());
            }
        }
    }

    #[test]
    fn refuses_what_the_gamepad_cannot_send() {
        for text in [
            "",
            "10 KEY_A 1",
            "10 BTN_SOUTH 2",
            "10 ABS_HAT0X 2",
            "10 ABS_MT_SLOT 0",
            "10 BTN_SOUTH",
            "-1 BTN_SOUTH 1",
            "10 NOT_A_CODE 1",
        ] {
            assert!(Recording::parse(text).is_err(), "{text:?}");
        }
    }
}
