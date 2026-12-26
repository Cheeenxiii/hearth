//! What the shell checks of the events of the program.

use hearth_peer::{Event, Introduction, is_device_name};

/// Devices that add one at the same time, far above what a home has.
const MAX_CANDIDATES: usize = 64;

/// The pairing under way, as the shell saw it. It signs the entry of a device upon
/// [`Event::Paired`], so the program may say that only of the device whose digits the player
/// confirmed.
#[derive(Default)]
pub(crate) struct Pairing {
    compared: Option<Introduction>,
    is_confirmed: bool,
}

impl Pairing {
    /// The player compared the digits.
    pub(crate) fn answer(&mut self, digits_are_the_same: bool) {
        self.is_confirmed = digits_are_the_same && self.compared.is_some();
    }

    /// Takes note of an event. False for one that no sound program tells.
    pub(crate) fn hear(&mut self, event: &Event) -> bool {
        match event {
            Event::Candidates(candidates) => {
                candidates.len() <= MAX_CANDIDATES
                    && candidates.iter().all(|one| is_device_name(&one.name))
            }
            Event::Compare { with, .. } => {
                *self = Self {
                    compared: Some(with.clone()),
                    is_confirmed: false,
                };
                is_device_name(&with.name)
            }
            Event::Paired {
                with, transport, ..
            } => {
                let pairing = std::mem::take(self);
                pairing.is_confirmed
                    && pairing.compared.as_ref() == Some(with)
                    && with.is_proven(transport)
            }
            Event::PairingFailed(_) => {
                *self = Self::default();
                true
            }
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use hearth_peer::{DeviceKind, Digits, PairingFailure, PublicKey, Random, SecretKey, Side};

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn device(name: &str) -> Result<(Introduction, PublicKey), Box<dyn std::error::Error>> {
        let transport = SecretKey::generate()?.public();
        let key = SecretKey::generate()?;
        Ok((
            Introduction::new(&key, &transport, DeviceKind::Console, name),
            transport,
        ))
    }

    fn compare(with: &Introduction) -> Result<Event, Box<dyn std::error::Error>> {
        let side = Side {
            key: with.key,
            transport: with.key,
        };
        let random = Random::generate()?;
        Ok(Event::Compare {
            digits: Digits::new((&side, &random), (&side, &random)),
            with: with.clone(),
        })
    }

    fn paired(with: &Introduction, transport: PublicKey) -> Event {
        Event::Paired {
            with: with.clone(),
            transport,
            address: ([127, 0, 0, 1], 1).into(),
        }
    }

    #[test]
    fn only_a_device_that_the_player_confirmed_is_paired() -> TestResult {
        let (one, transport) = device("One")?;
        let (other, other_transport) = device("Other")?;

        let mut pairing = Pairing::default();
        assert!(!pairing.hear(&paired(&one, transport)), "never compared");
        assert!(pairing.hear(&compare(&one)?));
        assert!(!pairing.hear(&paired(&one, transport)), "not confirmed");

        for (with, transport, is_sound) in [
            (&other, other_transport, false),
            (&one, other_transport, false),
            (&one, transport, true),
        ] {
            assert!(pairing.hear(&compare(&one)?));
            pairing.answer(true);
            assert_eq!(pairing.hear(&paired(with, transport)), is_sound);
        }
        assert!(!pairing.hear(&paired(&one, transport)), "told once");
        Ok(())
    }

    #[test]
    fn an_answer_holds_for_the_digits_it_was_given_to() -> TestResult {
        let (one, transport) = device("One")?;
        let mut pairing = Pairing::default();
        pairing.answer(true);
        assert!(pairing.hear(&compare(&one)?));
        assert!(!pairing.hear(&paired(&one, transport)));

        assert!(pairing.hear(&compare(&one)?));
        pairing.answer(true);
        assert!(pairing.hear(&Event::PairingFailed(PairingFailure::Lost)));
        assert!(!pairing.hear(&paired(&one, transport)));
        Ok(())
    }

    #[test]
    fn a_name_that_no_device_can_have_is_not_shown() -> TestResult {
        let (one, _) = device("One\nTwo")?;
        assert!(!Pairing::default().hear(&compare(&one)?));
        Ok(())
    }
}
