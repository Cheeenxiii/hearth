//! A game that moves, drawn on the processor.

/// Bytes after each line that are of no pixel.
const MARGIN: usize = 64;

/// The squares that stay in place, in red, green and blue, with their samples in BT.709 and
/// the narrow range.
pub const COLOURS: [([u8; 3], [u8; 3]); 6] = [
    ([255, 255, 255], [235, 128, 128]),
    ([0, 0, 0], [16, 128, 128]),
    ([255, 0, 0], [63, 102, 240]),
    ([0, 255, 0], [173, 42, 26]),
    ([0, 0, 255], [32, 240, 118]),
    ([192, 48, 32], [83, 106, 192]),
];
pub const SQUARE: usize = 32;

pub struct Picture {
    pub pitch: usize,
    /// B, G, R and a byte that means nothing.
    pub pixels: Vec<u8>,
}

/// The picture of number `time`: hills that slide, balls that cross them, and the squares.
pub fn draw((width, height): (u32, u32), time: usize) -> Picture {
    let (width, height) = (width as usize, height as usize);
    let pitch = 4 * width + MARGIN;
    let mut pixels = vec![0xa5; pitch * height];
    for (y, line) in pixels.chunks_exact_mut(pitch).enumerate() {
        for (x, pixel) in line[..4 * width].chunks_exact_mut(4).enumerate() {
            let [r, g, b] = colour(x, y, width, height, time);
            pixel[..3].copy_from_slice(&[b, g, r]);
        }
    }
    Picture { pitch, pixels }
}

fn colour(x: usize, y: usize, width: usize, height: usize, time: usize) -> [u8; 3] {
    if y < SQUARE
        && let Some((colour, _)) = COLOURS.get(x / SQUARE)
    {
        return *colour;
    }
    for ball in 0..5 {
        let left = (ball * 211 + time * (3 + ball)) % width;
        let top = (ball * 97 + time * 2) % height;
        if x.abs_diff(left).pow(2) + y.abs_diff(top).pow(2) < 400 {
            return [[230, 60, 40], [40, 190, 220], [240, 210, 60]][ball % 3];
        }
    }
    let x = x + 4 * time;
    let hills = (x as f32 / 37.0).sin() * 24.0 + (x as f32 / 90.0).cos() * 40.0;
    let ground = y as f32 > height as f32 / 2.0 + hills;
    let grain = ((x * 13) ^ (y * 7)) % 12;
    let shade = (y * 90 / height + grain) as u8;
    if ground {
        [50 + shade, 100 + shade, 40 + shade / 2]
    } else {
        [70 + shade / 2, 110 + shade, 160 + shade / 2]
    }
}
