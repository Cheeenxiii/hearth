//! A Windows program that the tests write.

/// The least of a Windows program with windows, `size` bytes long.
pub fn program(size: usize) -> Vec<u8> {
    let mut bytes = vec![0; size.max(0x100)];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[0x3c] = 0x40;
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    bytes[0x44..0x46].copy_from_slice(&0x8664u16.to_le_bytes());
    bytes[0x40 + 92] = 2;
    bytes
}
