//! Geometric checks of home on a capture, from the sizes of
//! `docs/design/design-system.md` and the layout rules of
//! `docs/design/templates.md` and `experience.md`. Each check samples
//! points that are flat colour whatever the art: mid-height of the recent
//! row, inside a tile and in the gap before it.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context, Result, ensure};

/// `bgBase`, the screen background.
const BG_BASE: [u8; 3] = [0x10, 0x11, 0x13];

// Sizes in design units (`Metrics`).
const MARGIN_X: f64 = 64.0;
const MARGIN_TOP: f64 = 40.0;
const STATUS_BAR_HEIGHT: f64 = 48.0;
const HOME_TILE: f64 = 304.0;
const HOME_TILE_GAP: f64 = 28.0;
const HOME_ROW_GAP: f64 = 74.0;
const SYSTEM_ROW_BOTTOM: f64 = 146.0;
const SYSTEM_BUTTON: f64 = 88.0;
const SPACE4: f64 = 16.0;
const LABEL_LINE: f64 = 28.0;
const ICON_SIZE: f64 = 34.0;

/// Pixels inside an edge where a sample no longer touches its antialiasing.
const INSET: f64 = 3.0;

/// A capture, 8-bit RGBA.
pub struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Frame {
    pub fn read(path: &Path) -> Result<Frame> {
        let decoder = png::Decoder::new(BufReader::new(File::open(path)?));
        let mut reader = decoder.read_info()?;
        let mut pixels = vec![0; reader.output_buffer_size().context("capture too large")?];
        let info = reader.next_frame(&mut pixels)?;
        ensure!(
            info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight,
            "{} is {:?} {:?}, expected 8-bit RGBA",
            path.display(),
            info.color_type,
            info.bit_depth
        );
        pixels.truncate(info.buffer_size());
        Ok(Frame {
            width: info.width,
            height: info.height,
            pixels,
        })
    }

    /// Whether the pixel at `(x, y)`, rounded down, is `bgBase`; `None`
    /// outside the frame.
    fn is_background(&self, x: f64, y: f64) -> Option<bool> {
        if x < 0.0 || y < 0.0 || x >= f64::from(self.width) || y >= f64::from(self.height) {
            return None;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        self.pixels
            .get(index..index + 3)
            .map(|pixel| pixel == BG_BASE)
    }

    /// Whether any pixel of the rectangle is not `bgBase`.
    fn draws_in(&self, left: f64, top: f64, right: f64, bottom: f64) -> bool {
        let mut y = top.max(0.0);
        while y < bottom {
            let mut x = left.max(0.0);
            while x < right {
                if self.is_background(x, y) == Some(false) {
                    return true;
                }
                x += 1.0;
            }
            y += 1.0;
        }
        false
    }
}

/// Home's geometry on one output size.
pub struct Home {
    unit: f64,
    width: f64,
    height: f64,
}

impl Home {
    pub fn new(frame: &Frame) -> Home {
        let height = f64::from(frame.height);
        Home {
            unit: height / 1080.0,
            width: f64::from(frame.width),
            height,
        }
    }

    fn px(&self, units: f64) -> f64 {
        units * self.unit
    }

    /// Whole tiles between the margins.
    fn fit(&self) -> usize {
        let room = self.width / self.unit - 2.0 * MARGIN_X + HOME_TILE_GAP;
        (room / (HOME_TILE + HOME_TILE_GAP)).floor().max(1.0) as usize
    }

    /// Whether the shell has drawn home: its background, and the first tile
    /// of the recent row.
    pub fn shows_home(&self, frame: &Frame) -> bool {
        frame.is_background(self.width / 2.0, self.height / 5.0) == Some(true)
            && frame.is_background(self.px(MARGIN_X) + INSET, self.row_middle()) == Some(false)
    }

    /// The y of the middle of the recent row.
    fn row_middle(&self) -> f64 {
        self.system_row_top() - self.px(HOME_ROW_GAP + HOME_TILE / 2.0)
    }

    fn system_row_top(&self) -> f64 {
        self.height - self.px(SYSTEM_ROW_BOTTOM + SYSTEM_BUTTON)
    }

    /// The recent row of `tiles` tiles, focus moved right from the first
    /// tile to `focus`: the row scrolls by whole tiles, as little as keeps
    /// the focused tile between the margins, so a tile starts at `marginX`
    /// and the tile before it, if any, shows its edge in the margin.
    pub fn check_row(&self, frame: &Frame, focus: usize, tiles: usize) -> Vec<String> {
        let fit = self.fit();
        let first = (focus + 1)
            .saturating_sub(fit)
            .min(tiles.saturating_sub(fit));
        let y = self.row_middle();
        let step = self.px(HOME_TILE + HOME_TILE_GAP);
        let mut failures = Vec::new();
        for tile in 0..tiles {
            let offset = tile as f64 - first as f64;
            let left = self.px(MARGIN_X) + offset * step;
            if frame.is_background(left + INSET, y) == Some(true) {
                failures.push(format!("tile {tile} does not start at x = {left:.0}"));
            }
            let gap = left - self.px(HOME_TILE_GAP) / 2.0;
            if frame.is_background(gap, y) == Some(false) {
                failures.push(format!(
                    "the gap before tile {tile} at x = {gap:.0} is drawn"
                ));
            }
        }
        failures
    }

    /// The focused system button's label, centred beneath it, shows only
    /// while the system row has the focus.
    pub fn check_system_label(&self, frame: &Frame, focused: bool) -> Vec<String> {
        let top = self.system_row_top() + self.px(SYSTEM_BUTTON + SPACE4);
        let half = self.px(SYSTEM_BUTTON);
        let centre = self.width / 2.0;
        let drawn = frame.draws_in(centre - half, top, centre + half, top + self.px(LABEL_LINE));
        match (focused, drawn) {
            (true, false) => vec!["the focused system button has no label".to_owned()],
            (false, true) => vec!["a label shows under an unfocused system button".to_owned()],
            _ => Vec::new(),
        }
    }

    /// The controllers stand at the left of the status bar.
    pub fn check_controllers(&self, frame: &Frame) -> Vec<String> {
        let top = self.px(MARGIN_TOP);
        let left = self.px(MARGIN_X);
        if frame.draws_in(
            left,
            top,
            left + self.px(ICON_SIZE),
            top + self.px(STATUS_BAR_HEIGHT),
        ) {
            Vec::new()
        } else {
            vec!["no controller at the left of the status bar".to_owned()]
        }
    }
}
