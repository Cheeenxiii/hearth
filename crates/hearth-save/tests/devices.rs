//! Devices that play, choose, return, delete and meet in any order end with the same saves.

use std::collections::BTreeSet;
use std::io;

use hearth_save::{Digest, Made, Record, Relation, SessionId};

const DEVICES: usize = 4;

/// Numbers that are the same at each run (xorshift).
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

fn made() -> io::Result<Made> {
    Ok(Made {
        session: SessionId::generate()?,
        console: String::new(),
        console_name: String::new(),
        written: 0,
        play_time: 0,
        unknown: serde_json::Map::new(),
    })
}

/// Few contents, so that devices that did not meet often write the same one.
fn content(numbers: &mut Numbers) -> Digest {
    Digest::from_bytes([numbers.below(3) as u8; 32])
}

/// The saves that wait on a device once it has got `save`.
fn receive(current: &mut Vec<Record>, mut save: Record) {
    while let Some(index) = current
        .iter()
        .position(|other| save.relation(other) == Relation::Same)
    {
        save = save.joined(&current.remove(index));
    }
    current.push(save);
    for index in 0..current.len() {
        for deletion in current.clone() {
            if let Some(outlived) = current[index].outliving(&deletion) {
                current[index] = outlived;
            }
        }
    }
    let all = current.clone();
    current.retain(|save| {
        !all.iter()
            .any(|other| save.relation(other) == Relation::Older)
    });
}

fn act(current: &mut Vec<Record>, numbers: &mut Numbers) -> io::Result<()> {
    let new = match (current.len(), numbers.below(8)) {
        (0, _) => Record::first(content(numbers), None, made()?)?,
        (1, 0) => Record::deleted(&[&current[0]], made()?)?,
        (1, _) => current[0].next(content(numbers), None, made()?)?,
        (count, _) => {
            let chosen = numbers.below(count);
            let others: Vec<_> = (0..count)
                .filter(|index| *index != chosen)
                .map(|index| &current[index])
                .collect();
            current[chosen].chosen_over(&others, made()?)?
        }
    };
    *current = vec![new];
    Ok(())
}

fn contents(current: &[Record]) -> BTreeSet<Option<Digest>> {
    current.iter().map(|save| save.content).collect()
}

#[test]
fn every_order_of_meetings_ends_the_same() -> io::Result<()> {
    for seed in 1..=2_000_u64 {
        let mut numbers = Numbers(0x9e37_79b9_7f4a_7c15 ^ seed);
        let mut devices: Vec<Vec<Record>> = vec![Vec::new(); DEVICES];
        for _ in 0..12 {
            let one = numbers.below(DEVICES);
            if numbers.below(2) == 0 {
                act(&mut devices[one], &mut numbers)?;
            } else {
                for save in devices[numbers.below(DEVICES)].clone() {
                    receive(&mut devices[one], save);
                }
            }
        }
        for _ in 0..DEVICES {
            for one in 0..DEVICES {
                for other in 0..DEVICES {
                    for save in devices[other].clone() {
                        receive(&mut devices[one], save);
                    }
                }
            }
        }
        for device in &devices {
            assert_eq!(contents(device), contents(&devices[0]), "seed {seed}");
            for save in device {
                let revision = &save.revision;
                assert!(!revision.ancestors.contains(&revision.id), "seed {seed}");
                assert!(
                    revision.ancestors.is_disjoint(&revision.same),
                    "seed {seed}"
                );
            }
        }
    }
    Ok(())
}
