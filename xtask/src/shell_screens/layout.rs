//! Geometric checks on the captures, from the sizes of
//! `docs/design/design-system.md` and the layout rules of
//! `docs/design/templates.md` and `experience.md`, written out here rather
//! than read from `Metrics` so that the captures are checked against the
//! design, not against the code that draws them. Each check samples points
//! that are flat colour whatever the art: mid-height of the recent row,
//! inside a tile and in the gap before it.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context, Result, ensure};

/// `bgBase`, the screen background: design-system.md, "Colour".
const BG_BASE: [u8; 3] = [0x10, 0x11, 0x13];
/// `bgRaised`, an empty slot and the Library tile.
const BG_RAISED: [u8; 3] = [0x18, 0x19, 0x1c];
/// `focusRing`.
const FOCUS_RING: [u8; 3] = [0xff, 0xff, 0xff];

// Sizes in design units, from design-system.md, "Sizes", except where noted.
/// `marginX`.
const MARGIN_X: f64 = 64.0;
/// `marginTop`.
const MARGIN_TOP: f64 = 40.0;
/// `statusBarHeight`.
const STATUS_BAR_HEIGHT: f64 = 48.0;
/// `homeTile`.
const HOME_TILE: f64 = 304.0;
/// `homeTileGap`.
const HOME_TILE_GAP: f64 = 28.0;
/// `homeRowGap`.
const HOME_ROW_GAP: f64 = 74.0;
/// `systemRowBottom`.
const SYSTEM_ROW_BOTTOM: f64 = 146.0;
/// `systemButton`.
const SYSTEM_BUTTON: f64 = 88.0;
/// `systemButtonGap`.
const SYSTEM_BUTTON_GAP: f64 = 40.0;
/// `focusGap`, `focusRingWidth`.
const FOCUS_GAP: f64 = 4.0;
const FOCUS_RING_WIDTH: f64 = 5.0;
/// Slots of the recent row: experience.md, "Home".
pub const ROW_SLOTS: usize = 12;
/// `space2`: the gaps of the controllers in the status bar, which the
/// design leaves to `ControllerStatus.qml`.
const SPACE2: f64 = 8.0;
/// `space4`: the label under a focused system button (design-system.md,
/// "Components", SystemButton, places the label beneath it), and the inset
/// of the Library tile's text.
const SPACE4: f64 = 24.0;
/// `space6`: from the status bar to the library grid, `LibraryView.qml`'s
/// gap until the T2 header of templates.md, "Templates", is built.
const SPACE6: f64 = 48.0;
/// The line of label type: design-system.md, "Type".
const LABEL_LINE: f64 = 28.0;
/// `iconSize`.
const ICON_SIZE: f64 = 34.0;
/// `playerDot`.
const PLAYER_DOT: f64 = 32.0;
/// `radiusLarge`, the corner of a tile.
const RADIUS_LARGE: f64 = 22.0;
/// `overlayPanelWidth`, the HOME menu's panel.
const OVERLAY_PANEL_WIDTH: f64 = 480.0;
/// `panelPaddingX`.
const PANEL_PADDING_X: f64 = 32.0;

/// The stand-in controllers, each a player dot in the status bar.
const CONTROLLERS: usize = 2;

/// Pixels inside an edge where a sample no longer touches its antialiasing.
const INSET: f64 = 3.0;

/// A capture, 8-bit RGBA.
#[derive(Clone, PartialEq, Eq)]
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

    /// Whether the pixel at `(x, y)`, rounded down, is `colour`; `None`
    /// outside the frame.
    fn is(&self, x: f64, y: f64, colour: [u8; 3]) -> Option<bool> {
        if x < 0.0 || y < 0.0 || x >= f64::from(self.width) || y >= f64::from(self.height) {
            return None;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        self.pixels
            .get(index..index + 3)
            .map(|pixel| pixel == colour)
    }

    /// Whether the pixel at `(x, y)` is `bgBase`; `None` outside the frame.
    fn is_background(&self, x: f64, y: f64) -> Option<bool> {
        self.is(x, y, BG_BASE)
    }

    /// Whether any pixel of the rectangle, inside the frame, is not
    /// `colour`.
    fn differs_in(&self, left: f64, top: f64, right: f64, bottom: f64, colour: [u8; 3]) -> bool {
        let mut y = top.max(0.0);
        while y < bottom {
            let mut x = left.max(0.0);
            while x < right {
                if self.is(x, y, colour) == Some(false) {
                    return true;
                }
                x += 1.0;
            }
            y += 1.0;
        }
        false
    }

    /// Whether any pixel of the rectangle is not `bgBase`.
    fn draws_in(&self, left: f64, top: f64, right: f64, bottom: f64) -> bool {
        self.differs_in(left, top, right, bottom, BG_BASE)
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

    /// The first tile at `marginX` once focus moved right from the first
    /// tile to `focus`: the row scrolls by whole tiles, as little as keeps
    /// the focused tile between the margins.
    fn first(&self, focus: usize, tiles: usize) -> usize {
        let fit = self.fit();
        (focus + 1)
            .saturating_sub(fit)
            .min(tiles.saturating_sub(fit))
    }

    /// The left edge of tile `tile`.
    fn tile_left(&self, tile: usize, first: usize) -> f64 {
        let offset = tile as f64 - first as f64;
        self.px(MARGIN_X) + offset * self.px(HOME_TILE + HOME_TILE_GAP)
    }

    /// The recent row of `tiles` elements, focus on `focus`: a tile starts
    /// at `marginX` and the tile before it, if any, shows its edge in the
    /// margin; nothing follows the last tile; only the focused tile has the
    /// focus ring.
    pub fn check_row(&self, frame: &Frame, focus: usize, tiles: usize) -> Vec<String> {
        let first = self.first(focus, tiles);
        let y = self.row_middle();
        let ring = self.px(FOCUS_GAP + FOCUS_RING_WIDTH / 2.0);
        let mut failures = Vec::new();
        for tile in 0..tiles {
            let left = self.tile_left(tile, first);
            if frame.is_background(left + INSET, y) == Some(true) {
                failures.push(format!("tile {tile} does not start at x = {left:.0}"));
            }
            let gap = left - self.px(HOME_TILE_GAP) / 2.0;
            if frame.is_background(gap, y) == Some(false) {
                failures.push(format!(
                    "the gap before tile {tile} at x = {gap:.0} is drawn"
                ));
            }
            let ringed = frame.is(left - ring, y, FOCUS_RING);
            match (tile == focus, ringed) {
                (true, Some(false)) => failures.push(format!("tile {tile} has no focus ring")),
                (false, Some(true)) => {
                    failures.push(format!("tile {tile} has a focus ring, unfocused"))
                }
                _ => {}
            }
        }
        let after = self.tile_left(tiles, first);
        if frame.is_background(after + INSET, y) == Some(false) {
            failures.push(format!("a tile follows the last one, at x = {after:.0}"));
        }
        failures
    }

    /// The tiles from `from` on, with focus on `focus` of `tiles`: empty
    /// slots, flat `bgRaised` with nothing drawn in them, then the Library
    /// tile when `library_tile`, which shows its name and the game count.
    pub fn check_slots(
        &self,
        frame: &Frame,
        focus: usize,
        tiles: usize,
        from: usize,
        library_tile: bool,
    ) -> Vec<String> {
        let first = self.first(focus, tiles);
        let top = self.row_middle() - self.px(HOME_TILE / 2.0);
        // Inside the rounded corners.
        let inset = self.px(RADIUS_LARGE);
        let mut failures = Vec::new();
        for tile in from..tiles {
            let left = self.tile_left(tile, first);
            let (inner_left, inner_right) = (left + inset, left + self.px(HOME_TILE) - inset);
            let (inner_top, inner_bottom) = (top + inset, top + self.px(HOME_TILE) - inset);
            if inner_left < 0.0 || inner_right > f64::from(frame.width) {
                continue;
            }
            let drawn =
                frame.differs_in(inner_left, inner_top, inner_right, inner_bottom, BG_RAISED);
            if library_tile && tile + 1 == tiles {
                if !drawn {
                    failures.push(format!("the Library tile {tile} shows no text"));
                }
            } else if drawn || frame.is(inner_left, inner_top, BG_RAISED) != Some(true) {
                failures.push(format!("the empty slot {tile} is not flat bgRaised"));
            }
        }
        failures
    }

    /// The system row has no button until Import and Settings have their
    /// screens: nothing is drawn where its buttons and their labels go.
    pub fn check_system_row_empty(&self, frame: &Frame) -> Vec<String> {
        let top = self.system_row_top();
        let half = self.px(SYSTEM_BUTTON * 1.5 + SYSTEM_BUTTON_GAP);
        let centre = self.width / 2.0;
        let bottom = top + self.px(SYSTEM_BUTTON + SPACE4 + LABEL_LINE);
        if frame.draws_in(centre - half, top, centre + half, bottom) {
            vec!["the system row draws something".to_owned()]
        } else {
            Vec::new()
        }
    }

    /// The controllers stand at the left of the status bar: the controller
    /// icon, then one player dot for each stand-in controller, and no more.
    pub fn check_controllers(&self, frame: &Frame) -> Vec<String> {
        let top = self.px(MARGIN_TOP);
        let left = self.px(MARGIN_X);
        let mut failures = Vec::new();
        if !frame.draws_in(
            left,
            top,
            left + self.px(ICON_SIZE),
            top + self.px(STATUS_BAR_HEIGHT),
        ) {
            failures.push("no controller icon at the left of the status bar".to_owned());
        }
        let middle = top + self.px(STATUS_BAR_HEIGHT) / 2.0;
        for dot in 0..=CONTROLLERS {
            let dot_left = left + self.px(ICON_SIZE + SPACE2 + dot as f64 * (PLAYER_DOT + SPACE2));
            // Left of the number, inside the dot.
            let x = dot_left + self.px(PLAYER_DOT * 0.2);
            let drawn = frame.is_background(x, middle) == Some(false);
            match (dot < CONTROLLERS, drawn) {
                (true, false) => failures.push(format!("no player dot {} at x = {x:.0}", dot + 1)),
                (false, true) => failures.push(format!("more than {CONTROLLERS} player dots")),
                _ => {}
            }
        }
        failures
    }

    /// Whether the library is open: its grid's first cell is drawn under
    /// the status bar, where home has nothing.
    pub fn shows_library(&self, frame: &Frame) -> bool {
        let top = self.px(MARGIN_TOP + STATUS_BAR_HEIGHT + SPACE6 + RADIUS_LARGE);
        frame.is_background(self.px(MARGIN_X + RADIUS_LARGE), top) == Some(false)
    }

    /// Whether the HOME menu shows: its panel's padding, right of its
    /// content, is not the screen background.
    pub fn shows_menu(&self, frame: &Frame) -> bool {
        let x = self.px(OVERLAY_PANEL_WIDTH - PANEL_PADDING_X / 2.0);
        frame.is_background(x, self.height / 2.0) == Some(false)
    }
}
