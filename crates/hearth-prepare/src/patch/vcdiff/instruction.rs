//! The instructions of a window, and the addresses that its copies start from.

use super::super::{PatchError, take_array};
use super::integer;

/// What an instruction does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    /// Repeats one byte of the data.
    Run,
    /// Adds bytes of the data.
    Add,
    /// Copies bytes from an address, told in one of nine ways.
    Copy(u8),
}

/// The one or two instructions of `code`, each with its size, or 0 when the size follows: the
/// default code table (RFC 3284, 5.6).
pub(super) fn of(code: u8) -> [Option<(Kind, u8)>; 2] {
    let add = |size| Some((Kind::Add, size));
    let copy = |mode, size| Some((Kind::Copy(mode), size));
    match code {
        0 => [Some((Kind::Run, 0)), None],
        1..=18 => [add(code - 1), None],
        19..=162 => {
            let (mode, size) = ((code - 19) / 16, (code - 19) % 16);
            [copy(mode, if size == 0 { 0 } else { size + 3 }), None]
        }
        163..=234 => {
            let (mode, pair) = ((code - 163) / 12, (code - 163) % 12);
            [add(pair / 3 + 1), copy(mode, pair % 3 + 4)]
        }
        235..=246 => {
            let (mode, size) = ((code - 235) / 4, (code - 235) % 4);
            [add(size + 1), copy(mode + 6, 4)]
        }
        247..=255 => [copy(code - 247, 4), add(1)],
    }
}

/// The addresses of a window, which are told from the last ones (RFC 3284, 5.3).
pub(super) struct Addresses<'a> {
    rest: &'a [u8],
    near: [u64; 4],
    next_near: usize,
    same: [u64; 3 * 256],
}

impl<'a> Addresses<'a> {
    pub fn new(section: &'a [u8]) -> Self {
        Self {
            rest: section,
            near: [0; 4],
            next_near: 0,
            same: [0; 3 * 256],
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    /// The next address, told in the way `mode`. It is before `here`, the address of the
    /// next byte of the window.
    pub fn next(&mut self, mode: u8, here: u64) -> Result<u64, PatchError> {
        let mode = usize::from(mode);
        let address = match mode {
            0 => Some(integer(&mut self.rest)?),
            1 => here.checked_sub(integer(&mut self.rest)?),
            2..=5 => self.near[mode - 2].checked_add(integer(&mut self.rest)?),
            _ => {
                let [byte] = take_array(&mut self.rest)?;
                Some(self.same[(mode - 6) * 256 + usize::from(byte)])
            }
        };
        let address = address
            .filter(|&address| address < here)
            .ok_or(PatchError::Damaged)?;
        self.near[self.next_near] = address;
        self.next_near = (self.next_near + 1) % self.near.len();
        self.same[(address % self.same.len() as u64) as usize] = address;
        Ok(address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_table_is_that_of_the_rfc() {
        let mut table = vec![[Some((Kind::Run, 0)), None]];
        table.extend((0..=17).map(|size| [Some((Kind::Add, size)), None]));
        for mode in 0..=8 {
            let sizes = [0].into_iter().chain(4..=18);
            table.extend(sizes.map(|size| [Some((Kind::Copy(mode), size)), None]));
        }
        for mode in 0..=8 {
            for add in 1..=4 {
                for copy in 4..=if mode < 6 { 6 } else { 4 } {
                    table.push([Some((Kind::Add, add)), Some((Kind::Copy(mode), copy))]);
                }
            }
        }
        table.extend((0..=8).map(|mode| [Some((Kind::Copy(mode), 4)), Some((Kind::Add, 1))]));
        assert_eq!(table.len(), 256);
        for (code, expected) in (0..=255).zip(table) {
            assert_eq!(of(code), expected, "{code}");
        }
    }

    #[test]
    fn an_address_is_told_from_the_last_ones() -> Result<(), PatchError> {
        // 1000, 10 before 2000, 5 after the first, 3 after the second, and the first again.
        let section = [0x87, 0x68, 10, 5, 3, (1000 % 256) as u8];
        let mut addresses = Addresses::new(&section);
        let same = 6 + (1000 % 768 / 256) as u8;
        for (mode, expected) in [(0, 1000), (1, 1990), (2, 1005), (3, 1993), (same, 1000)] {
            assert_eq!(addresses.next(mode, 2000)?, expected);
        }
        assert!(addresses.is_empty());
        assert!(addresses.next(0, 2000).is_err());
        Ok(())
    }

    #[test]
    fn an_address_that_is_not_made_yet_is_damaged() {
        for (section, mode) in [(&[10][..], 0), (&[11], 1), (&[10], 2), (&[0], 1)] {
            let mut addresses = Addresses::new(section);
            assert!(matches!(addresses.next(mode, 10), Err(PatchError::Damaged)));
        }
    }
}
