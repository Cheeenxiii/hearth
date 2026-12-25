//! Turns the pixels of a screen into what an encoder on the processor takes.
#![allow(unsafe_code)]

/// Y, then U and V at half the width and height: BT.709 in the narrow range.
pub struct Planes {
    width: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    sums: Sums,
}

/// Blue, green and red of two lines added up, after the pixel left of the first, which is the
/// first again.
struct Sums([Vec<i16>; 3]);

/// The part of blue, green and red in Y, with 15 bits after the point.
const Y: [i32; 3] = [2032, 20127, 5983];
const U: [i32; 3] = [14392, -11094, -3298];
const V: [i32; 3] = [-1320, -13072, 14392];

impl Planes {
    /// For pictures whose width and height are even.
    pub fn new(width: usize, height: usize) -> Self {
        let quarter = width / 2 * (height / 2);
        Self {
            width,
            y: vec![0; width * height],
            u: vec![0; quarter],
            v: vec![0; quarter],
            sums: Sums([(); 3].map(|()| vec![0; width + 1])),
        }
    }

    /// Takes a picture of this size in B, G, R and an ignored byte, in lines of `pitch` bytes.
    pub fn read(&mut self, pixels: &[u8], pitch: usize) {
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has the instructions.
            unsafe { self.convert_avx2(pixels, pitch) };
            return;
        }
        self.convert(pixels, pitch);
    }

    /// The same, compiled for the processors that have twice as wide registers.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn convert_avx2(&mut self, pixels: &[u8], pitch: usize) {
        self.convert(pixels, pitch);
    }

    #[inline(always)]
    fn convert(&mut self, pixels: &[u8], pitch: usize) {
        let width = self.width;
        let pairs = pixels
            .chunks(2 * pitch)
            .zip(self.y.chunks_exact_mut(2 * width))
            .zip(self.u.chunks_exact_mut(width / 2))
            .zip(self.v.chunks_exact_mut(width / 2));
        for (((lines, y), u), v) in pairs {
            let (first, second) = lines.split_at(pitch);
            let lines = [&first[..4 * width], &second[..4 * width]];
            let (y_first, y_second) = y.split_at_mut(width);
            luma(lines[0], y_first);
            luma(lines[1], y_second);
            self.sums.read(lines);
            chroma(&self.sums, u, U);
            chroma(&self.sums, v, V);
        }
    }
}

#[inline(always)]
fn luma(line: &[u8], y: &mut [u8]) {
    for (pixel, y) in line.chunks_exact(4).zip(y) {
        let sum =
            Y[0] * i32::from(pixel[0]) + Y[1] * i32::from(pixel[1]) + Y[2] * i32::from(pixel[2]);
        *y = ((sum + (16 << 15) + (1 << 14)) >> 15) as u8;
    }
}

impl Sums {
    #[inline(always)]
    fn read(&mut self, [first, second]: [&[u8]; 2]) {
        let [blue, green, red] = &mut self.0;
        let pixels = first.chunks_exact(4).zip(second.chunks_exact(4));
        let sums = blue[1..].iter_mut().zip(&mut green[1..]).zip(&mut red[1..]);
        for ((first, second), ((blue, green), red)) in pixels.zip(sums) {
            *blue = i16::from(first[0]) + i16::from(second[0]);
            *green = i16::from(first[1]) + i16::from(second[1]);
            *red = i16::from(first[2]) + i16::from(second[2]);
        }
        for sums in &mut self.0 {
            sums[0] = sums[1];
        }
    }
}

/// A sample is at the left one of its two pixels, between its two lines: it is made of that
/// pixel twice and of those on both sides.
#[inline(always)]
fn chroma(Sums([blue, green, red]): &Sums, samples: &mut [u8], [b, g, r]: [i32; 3]) {
    let count = samples.len();
    let [blue, green, red] = [blue, green, red].map(|sums| &sums[..2 * count + 1]);
    for (x, sample) in samples.iter_mut().enumerate() {
        let around = |sums: &[i16]| i32::from(sums[2 * x] + 2 * sums[2 * x + 1] + sums[2 * x + 2]);
        let sum = b * around(blue) + g * around(green) + r * around(red);
        *sample = ((sum + (128 << 18) + (1 << 17)) >> 18) as u8;
    }
}
