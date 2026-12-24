//! The cover of a game, in two halves of one colour each, for the captures of the shell and the
//! import in a virtual machine.

use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result};

/// The colours of the halves, left and right. The cover is twice as wide as high.
pub const HALVES: [[u8; 3]; 2] = [[0xc0, 0x40, 0x40], [0x40, 0x40, 0xc0]];
const SIZE: (u32, u32) = (2400, 1200);

/// Writes the cover as a PNG image.
pub fn write(path: &Path) -> Result<()> {
    let file =
        File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
    let (width, height) = SIZE;
    let mut cover = png::Encoder::new(file, width, height);
    cover.set_color(png::ColorType::Rgb);
    let half = usize::try_from(width / 2)?;
    let row = HALVES.map(|colour| colour.repeat(half)).concat();
    cover
        .write_header()?
        .write_image_data(&row.repeat(usize::try_from(height)?))?;
    Ok(())
}
