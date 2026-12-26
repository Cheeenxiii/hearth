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
/// The flame of the logo.
const FLAME: [u8; 3] = [0xff, 0x7a, 0x33];
/// `bgRaised`, an empty slot and the Library tile.
const BG_RAISED: [u8; 3] = [0x18, 0x19, 0x1c];
/// `focusRing`.
const FOCUS_RING: [u8; 3] = [0xff, 0xff, 0xff];
/// `success`.
pub const SUCCESS: [u8; 3] = [0x5f, 0xd3, 0x8d];
/// `warning`.
pub const WARNING: [u8; 3] = [0xf2, 0xc1, 0x4e];
/// `bgElevated`: a system button, the selected section of Settings, the
/// active tab, a dialog, and a focused row inside its frame.
const BG_ELEVATED: [u8; 3] = [0x22, 0x24, 0x28];

/// `accent`, the fill of a track.
const ACCENT: [u8; 3] = [0xf2, 0xf3, 0xf5];
/// `focusFill`: a focused system button, the part of a date being edited.
pub const FOCUS_FILL: [u8; 3] = [0xf2, 0xf3, 0xf5];

// Sizes in design units, from design-system.md, "Sizes", except where noted.
/// `marginX`.
pub const MARGIN_X: f64 = 64.0;
/// `marginTop`.
const MARGIN_TOP: f64 = 40.0;
/// `marginBottom`.
const MARGIN_BOTTOM: f64 = 36.0;
/// `glyphSize`, the height of the line of the hints.
const GLYPH_SIZE: f64 = 48.0;
/// `hintGap`, between two hints.
const HINT_GAP: f64 = 36.0;
/// `statusBarHeight`.
const STATUS_BAR_HEIGHT: f64 = 52.0;
/// `homeTile`.
const HOME_TILE: f64 = 360.0;
/// `homeTileGap`.
const HOME_TILE_GAP: f64 = 28.0;
/// `homeRowGap`.
const HOME_ROW_GAP: f64 = 74.0;
/// `systemRowBottom`.
const SYSTEM_ROW_BOTTOM: f64 = 146.0;
/// `systemButton`, `systemButtonGap`.
const SYSTEM_BUTTON: f64 = 96.0;
const SYSTEM_BUTTON_GAP: f64 = 40.0;
/// The buttons of the system row: Add, Settings, then Power.
const SYSTEM_BUTTONS: usize = 3;
/// `focusGap`, `focusRingWidth`.
const FOCUS_GAP: f64 = 4.0;
const FOCUS_RING_WIDTH: f64 = 5.0;
/// `tileFocusScale`.
const TILE_FOCUS_SCALE: f64 = 1.04;
/// `buttonFocusScale`.
const BUTTON_FOCUS_SCALE: f64 = 1.08;
/// `focusFrameWidth`, the frame of the focused entry of quick access.
const FOCUS_FRAME_WIDTH: f64 = 4.0;
/// `libraryTile`, the least width of a tile of the library, and
/// `libraryGap`.
const LIBRARY_TILE: f64 = 228.0;
const LIBRARY_GAP: f64 = 32.0;
/// Slots of the recent row: experience.md, "Home".
pub const ROW_SLOTS: usize = 12;
/// `space2`: the gaps between the controllers icon and the player dots, which
/// the design leaves to `ControllerStatus.qml`.
const SPACE2: f64 = 8.0;
/// `space3`: from the title of the focused tile to its focus ring.
const SPACE3: f64 = 16.0;
/// `space4`: from a system button to the label under it, and from the edges
/// of the Library tile to its icon (design-system.md, "Components").
const SPACE4: f64 = 24.0;
/// `space5`: around the game in the header of quick access.
const SPACE5: f64 = 32.0;
/// `space6`: from the status bar to the library grid, `LibraryView.qml`'s
/// gap until the T2 header of templates.md, "Templates", is built.
const SPACE6: f64 = 48.0;
/// The line of label type: design-system.md, "Type".
const LABEL_LINE: f64 = 38.0;
/// The line of title type.
const TITLE_LINE: f64 = 52.0;
/// The line of heading type.
const HEADING_LINE: f64 = 46.0;
/// `iconSize`.
const ICON_SIZE: f64 = 48.0;
/// `playerDot`.
const PLAYER_DOT: f64 = 40.0;
/// `radiusLarge`, the corner of a tile.
const RADIUS_LARGE: f64 = 22.0;
/// `overlayPanelWidth`, the panel of quick access and of the options of a
/// game.
const OVERLAY_PANEL_WIDTH: f64 = 640.0;
/// `panelPaddingX`, `panelPaddingY`.
const PANEL_PADDING_X: f64 = 32.0;
const PANEL_PADDING_Y: f64 = 40.0;
/// The lines of caption type under the game's title in quick access.
const CAPTION_LINE: f64 = 32.0;
/// `companionArt`.
const COMPANION_ART: f64 = 420.0;
/// `burnInShift`.
const BURN_IN_SHIFT: f64 = 24.0;
/// `rowHeight`, `rowPadding`, `iconRow`, `radiusMedium`: an entry of quick
/// access, a section or a row of Settings.
const ROW_HEIGHT: f64 = 80.0;
const ROW_PADDING: f64 = 28.0;
const ICON_ROW: f64 = 44.0;
const RADIUS_MEDIUM: f64 = 16.0;
/// `dialogWidth`.
const DIALOG_WIDTH: f64 = 800.0;
const BOOT_MESSAGE_WIDTH: f64 = 960.0;
/// `choiceWidth`, the card of a list to choose from.
const CHOICE_WIDTH: f64 = 640.0;
/// `panelArt`.
const PANEL_ART: f64 = 96.0;
/// `stepDot`, also the gap between two, and `stepDotActive`.
const STEP_DOT: f64 = 12.0;
const STEP_DOT_ACTIVE: f64 = 36.0;
/// The steps of an import.
const IMPORT_STEPS: usize = 3;

/// `settingsNavWidth`, `contentTop`, `descriptionBottom`: the columns of
/// Settings.
const SETTINGS_NAV_WIDTH: f64 = 470.0;
const CONTENT_TOP: f64 = 132.0;
const DESCRIPTION_BOTTOM: f64 = 100.0;
/// The line of body type, that of a description.
const BODY_LINE: f64 = 42.0;
/// `contentBottom`, `stageControlOffset`: the columns of a stage.
const CONTENT_BOTTOM: f64 = 980.0;
const STAGE_CONTROL_OFFSET: f64 = 32.0;
/// `buttonHeight`, `buttonStackWidth`.
const BUTTON_HEIGHT: f64 = 80.0;
const BUTTON_STACK_WIDTH: f64 = 440.0;
/// The sections of Settings on a console without network hardware: Display,
/// Sound, Controllers, Storage, Language and region and System.
pub const SETTINGS_SECTIONS: usize = 6;
/// The place of Storage among them.
pub const STORAGE_SECTION: usize = 3;
/// The place of Language and region among them.
pub const REGION_SECTION: usize = 4;
/// The place of Network, before Storage, on a console with that hardware.
pub const NETWORK_SECTION: usize = 3;
/// The rows of Language and region.
const REGION_ROWS: usize = 5;
/// The rows of Display on a console that cannot sleep, without a second
/// display: Interface size, Reduced motion, Screen off after, Picture, Fill
/// the screen and Around the picture.
const DISPLAY_ROWS: usize = 6;
/// The place of Screen off after among them.
pub const SCREEN_OFF_ROW: usize = 2;
/// The place of Fill the screen, the last row while it is on.
pub const FILL_ROW: usize = 4;
/// What the largest interface size multiplies every size by.
const LARGER: f64 = 1.3;

/// `noticeHeight`, `levelIndicatorWidth`, `sliderTrack`, `sliderValueWidth`:
/// the level indicator.
const NOTICE_HEIGHT: f64 = 80.0;
const LEVEL_INDICATOR_WIDTH: f64 = 480.0;
const SLIDER_TRACK: f64 = 8.0;
const SLIDER_VALUE_WIDTH: f64 = 112.0;

/// The groups of quick access over a game, on a console that cannot sleep:
/// Volume, then Close game, then Power.
const MENU_GROUPS: [usize; 3] = [1, 1, 1];
/// The place of Close game among the entries.
pub const CLOSE_GAME: usize = 1;
/// The place of Power, the last entry.
pub const POWER: usize = 2;
/// The picture of hearth-emu's test core, by quarter: top left, top right,
/// bottom left, bottom right.
const GAME_QUARTERS: [[u8; 3]; 4] = [
    [0xff, 0x00, 0x00],
    [0x00, 0xff, 0x00],
    [0x00, 0x00, 0xff],
    [0xff, 0xff, 0xff],
];

/// `profileTile`, `profileTileGap`: a column of a profile, narrow enough for
/// eight in the width available, and the gap between two.
const PROFILE_TILE: f64 = 192.0;
const PROFILE_TILE_GAP: f64 = 16.0;
const PROFILES_IN_ROW: f64 = 8.0;
/// `dialogArt`.
const DIALOG_ART: f64 = 120.0;
/// `profileAvatar`, on a profile's page.
const PROFILE_AVATAR: f64 = 360.0;
/// `avatarTile`, the least width of a picture to choose, and `avatarGap`.
const AVATAR_TILE: f64 = 144.0;
const AVATAR_GAP: f64 = 32.0;
/// `tabBarTop`, `tabPaddingY` and `tabbedContentTop`: the tab bar, and what
/// is under it.
const TAB_BAR_TOP: f64 = 122.0;
const TAB_PADDING_Y: f64 = 8.0;
const TABBED_CONTENT_TOP: f64 = 224.0;
/// `keyboardMaxHeight`, `textFieldWidth` and `textFieldZone`: text entry.
const KEYBOARD_MAX_HEIGHT: f64 = 520.0;
const TEXT_FIELD_WIDTH: f64 = 960.0;
const TEXT_FIELD_ZONE: f64 = 220.0;
/// The logo of the boot scene, whose H is `bootLogoSize` high: half the width
/// of the name, half its height, from its left edge to the middle of the
/// flame, and the room around it.
const LOGO_HALF_WIDTH: f64 = 326.0;
const LOGO_HALF_HEIGHT: f64 = 75.0;
const LOGO_FLAME: f64 = 60.6;
const LOGO_MARGIN: f64 = 10.0;

/// The stand-in controllers, each a player dot at the bottom left.
pub const CONTROLLERS: usize = 2;

/// Pixels inside an edge where a sample no longer touches its antialiasing.
const INSET: f64 = 3.0;
/// Pixels over which an edge in a sharp cover may spread: it falls between
/// two of the tile's pixels, themselves between two of the screen's.
const COVER_EDGE: usize = 2;

/// A colour under `scrim`.
fn under_scrim(colour: [u8; 3]) -> [u8; 3] {
    colour.map(|channel| (f64::from(channel) * 0.4).round() as u8)
}

/// Whether `holds` for any pixel of the rectangle.
fn any_pixel(
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
    holds: impl Fn(f64, f64) -> bool,
) -> bool {
    let mut y = top.max(0.0);
    while y < bottom {
        let mut x = left.max(0.0);
        while x < right {
            if holds(x, y) {
                return true;
            }
            x += 1.0;
        }
        y += 1.0;
    }
    false
}

/// How much a channel of a lit picture may change, out of 255, when the shell
/// draws the same text again: the edges of the text of a screen left alone
/// were seen to change by up to this much from one minute to the next.
const REDRAWN_TEXT: f64 = 3.0;
/// The rounding of a dimmed channel.
const ROUNDING: f64 = 1.0;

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

    /// The colour of the pixel at `(x, y)`, rounded down; `None` outside the
    /// frame.
    pub fn colour(&self, x: f64, y: f64) -> Option<[u8; 3]> {
        if x < 0.0 || y < 0.0 || x >= f64::from(self.width) || y >= f64::from(self.height) {
            return None;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        self.pixels
            .get(index..index + 3)
            .and_then(|pixel| pixel.try_into().ok())
    }

    /// Whether the frame is `lit` shown at `level`, from 0 (black) to 1.
    pub fn is_at_level(&self, lit: &Self, level: f64) -> bool {
        let tolerance = REDRAWN_TEXT * level + ROUNDING;
        let mut pixels = self.pixels.chunks_exact(4).zip(lit.pixels.chunks_exact(4));
        self.pixels.len() == lit.pixels.len()
            && pixels.all(|(shown, lit)| {
                (shown.iter().zip(lit).take(3)).all(|(&shown, &lit)| {
                    (f64::from(shown) - f64::from(lit) * level).abs() <= tolerance
                })
            })
    }

    /// Whether the pixel at `(x, y)` is `colour`; `None` outside the frame.
    fn is(&self, x: f64, y: f64, colour: [u8; 3]) -> Option<bool> {
        self.colour(x, y).map(|pixel| pixel == colour)
    }

    /// Whether the pixel at `(x, y)` is `bgBase`; `None` outside the frame.
    fn is_background(&self, x: f64, y: f64) -> Option<bool> {
        self.is(x, y, BG_BASE)
    }

    /// Whether any pixel of the rectangle, inside the frame, is not
    /// `colour`.
    fn differs_in(&self, left: f64, top: f64, right: f64, bottom: f64, colour: [u8; 3]) -> bool {
        any_pixel(left, top, right, bottom, |x, y| {
            self.is(x, y, colour) == Some(false)
        })
    }

    /// Whether any pixel of the rectangle, inside the frame, is not as in
    /// `earlier`.
    fn moved_in(&self, earlier: &Self, left: f64, top: f64, right: f64, bottom: f64) -> bool {
        any_pixel(left, top, right, bottom, |x, y| {
            self.colour(x, y) != earlier.colour(x, y)
        })
    }

    /// Whether any pixel of the rectangle is `colour`.
    fn holds(&self, left: f64, top: f64, right: f64, bottom: f64, colour: [u8; 3]) -> bool {
        (top as u32..bottom as u32).any(|y| {
            (left as u32..right as u32)
                .any(|x| self.is(f64::from(x), f64::from(y), colour) == Some(true))
        })
    }

    /// Whether any pixel of the rectangle is not `bgBase`.
    fn draws_in(&self, left: f64, top: f64, right: f64, bottom: f64) -> bool {
        self.differs_in(left, top, right, bottom, BG_BASE)
    }

    /// The lines of text of the rectangle, on a ground of `colour`.
    fn lines_in(&self, left: f64, top: f64, right: f64, bottom: f64, colour: [u8; 3]) -> usize {
        let drawn: Vec<bool> = (top as usize..bottom as usize)
            .map(|y| self.differs_in(left, y as f64, right, y as f64 + 1.0, colour))
            .collect();
        drawn
            .chunk_by(|above, below| above == below)
            .filter(|rows| rows[0])
            .count()
    }

    /// Whether a button from `left` to `right`, the middle of its height at
    /// `y`, has a label at its centre.
    fn labels_button(&self, left: f64, right: f64, y: f64) -> bool {
        let quarter = (right - left) / 4.0;
        self.colour(left + (right - left) / 10.0, y)
            .is_some_and(|fill| {
                self.differs_in(left + quarter, y - 1.0, right - quarter, y + 1.0, fill)
            })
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

    /// The geometry at the largest interface size.
    pub fn larger(frame: &Frame) -> Home {
        let home = Home::new(frame);
        Home {
            unit: home.unit * LARGER,
            ..home
        }
    }

    pub fn px(&self, units: f64) -> f64 {
        units * self.unit
    }

    /// The height of a line of text, which is a whole number of pixels.
    fn line(&self, units: f64) -> f64 {
        self.px(units).round()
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

    /// Whether the frame is the boot scene: the logo from its first letter to
    /// its last, the flame in its H, in the middle of the background, and
    /// nothing else.
    pub fn shows_boot_scene(&self, frame: &Frame) -> bool {
        let (x, y) = (self.width / 2.0, self.height / 2.0);
        let (half_width, half_height) = (self.px(LOGO_HALF_WIDTH), self.px(LOGO_HALF_HEIGHT));
        let margin = self.px(LOGO_MARGIN);
        let (left, right) = (x - half_width - margin, x + half_width + margin);
        let (top, bottom) = (y - half_height - margin, y + half_height + margin);
        let flame = (
            x - half_width + self.px(LOGO_FLAME),
            y + half_height - margin,
        );
        frame.draws_in(left, top, left + 3.0 * margin, bottom)
            && frame.draws_in(right - 3.0 * margin, top, right, bottom)
            && frame.is(flame.0, flame.1, FLAME) == Some(true)
            && !frame.draws_in(0.0, 0.0, self.width, top)
            && !frame.draws_in(0.0, bottom, self.width, self.height)
            && !frame.draws_in(0.0, top, left, bottom)
            && !frame.draws_in(right, top, self.width, bottom)
    }

    /// Whether the flame of the boot scene is out: the background alone.
    pub fn shows_flame_out(&self, frame: &Frame) -> bool {
        !frame.draws_in(0.0, 0.0, self.width, self.height)
    }

    /// Whether the failure screen shows with its row `focused`, of two: a frame
    /// around the row, whose label starts inside it, and the other row under
    /// or above it.
    pub fn shows_failure(&self, frame: &Frame, focused: usize) -> bool {
        let middle = self.width / 2.0;
        let half = (self.px(BOOT_MESSAGE_WIDTH) / 2.0).min(middle - self.px(MARGIN_X));
        let edges: Vec<f64> = (0..self.height as usize)
            .map(|y| y as f64)
            .filter(|&y| frame.is(middle, y, FOCUS_RING) == Some(true))
            .collect();
        let (Some(&top), Some(&bottom)) = (edges.first(), edges.last()) else {
            return false;
        };
        let labelled = |top: f64| {
            let (left, inset) = (middle - half, self.px(ROW_PADDING));
            frame.lines_in(
                left + inset,
                top + INSET,
                middle - INSET,
                top + self.px(ROW_HEIGHT) - 2.0 * INSET,
                BG_BASE,
            ) > 0
        };
        let below = labelled(bottom);
        self.shows_hint(frame)
            && bottom - top < self.px(2.0 * ROW_HEIGHT)
            && below == (focused == 0)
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

    /// Whether the focus ring is drawn at the left of an element that starts
    /// at `left`, on the line `y` that crosses its middle: whether `focusRing`
    /// shows anywhere across the ring's width, wherever its edges round to;
    /// `None` when that is not wholly in the frame. `grown` is by how much the
    /// element is drawn past `left`, and its scale.
    fn ringed(&self, frame: &Frame, left: f64, y: f64, grown: (f64, f64)) -> Option<bool> {
        let (past, scale) = grown;
        let edge = left - past;
        let mut x = edge - self.px((FOCUS_GAP + FOCUS_RING_WIDTH) * scale);
        let mut ringed = false;
        while x < edge - self.px(FOCUS_GAP * scale) {
            ringed |= frame.is(x, y, FOCUS_RING)?;
            x += 1.0;
        }
        Some(ringed)
    }

    /// By how much an element `size` units wide is drawn past its left at
    /// `scale`, and that scale.
    fn grown(&self, size: f64, scale: f64) -> (f64, f64) {
        (self.px(size * (scale - 1.0) / 2.0), scale)
    }

    /// The recent row of `tiles` elements, focus on `focus`: a tile starts
    /// at `marginX` and the tile before it, if any, shows its edge in the
    /// margin; nothing follows the last tile; only the focused tile has the
    /// focus ring.
    pub fn check_row(&self, frame: &Frame, focus: usize, tiles: usize) -> Vec<String> {
        let first = self.first(focus, tiles);
        let y = self.row_middle();
        let mut failures = Vec::new();
        for tile in 0..tiles {
            let left = self.tile_left(tile, first);
            if frame.is_background(left + INSET, y) == Some(true) {
                failures.push(format!("tile {tile} does not start at x = {left:.0}"));
            }
            // Clear of the focused tile, which reaches into the gaps beside it.
            let into = if tile == focus {
                0.8
            } else if tile == focus + 1 {
                0.2
            } else {
                0.5
            };
            let gap = left - self.px(HOME_TILE_GAP * into);
            if frame.is_background(gap, y) == Some(false) {
                failures.push(format!(
                    "the gap before tile {tile} at x = {gap:.0} is drawn"
                ));
            }
            let scale = if tile == focus { TILE_FOCUS_SCALE } else { 1.0 };
            let ringed = self.ringed(frame, left, y, self.grown(HOME_TILE, scale));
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
    /// tile when `library_tile`, which shows its icon and the game count.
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
            if library_tile && tile + 1 == tiles {
                failures.extend(self.check_library_tile(frame, left, top));
            } else if frame.differs_in(inner_left, inner_top, inner_right, inner_bottom, BG_RAISED)
                || frame.is(inner_left, inner_top, BG_RAISED) != Some(true)
            {
                failures.push(format!("the empty slot {tile} is not flat bgRaised"));
            }
        }
        failures
    }

    /// The Library tile that starts at `(left, top)`: its icon at the top
    /// left, one square in each quarter, and the game count on one line at
    /// the bottom.
    fn check_library_tile(&self, frame: &Frame, left: f64, top: f64) -> Vec<String> {
        let half = self.px(ICON_SIZE / 2.0);
        let (icon_left, icon_top) = (left + self.px(SPACE4), top + self.px(SPACE4));
        let mut failures = Vec::new();
        for (quarter, (column, row)) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .into_iter()
            .enumerate()
        {
            let x = icon_left + column * half;
            let y = icon_top + row * half;
            if !frame.differs_in(
                x + INSET,
                y + INSET,
                x + half - INSET,
                y + half - INSET,
                BG_RAISED,
            ) {
                failures.push(format!(
                    "the Library tile's icon lacks its quarter {quarter}"
                ));
            }
        }
        let count_bottom = top + self.px(HOME_TILE - SPACE4);
        if !frame.differs_in(
            icon_left,
            count_bottom - self.px(HEADING_LINE),
            left + self.px(HOME_TILE - SPACE4),
            count_bottom,
            BG_RAISED,
        ) {
            failures.push("the Library tile shows no game count".to_owned());
        }
        failures
    }

    /// The cover of the tile `tile`, in two halves of one colour each, fills
    /// the tile to its edges, cropped, and is sharp where they meet.
    pub fn check_cover(&self, frame: &Frame, tile: usize, halves: [[u8; 3]; 2]) -> Vec<String> {
        let left = self.tile_left(tile, 0) + INSET;
        let right = left + self.px(HOME_TILE) - 2.0 * INSET;
        let y = self.row_middle();
        let mut failures = Vec::new();
        for (x, half) in [left, right].into_iter().zip(halves) {
            if frame.is(x, y, half) != Some(true) {
                failures.push(format!("the cover of tile {tile} is not at x = {x:.0}"));
            }
        }
        let blurred = (left as u32..right as u32)
            .filter_map(|x| frame.colour(f64::from(x), y))
            .filter(|colour| !halves.contains(colour))
            .count();
        if blurred > COVER_EDGE {
            failures.push(format!(
                "the cover of tile {tile} is blurred over {blurred} pixels"
            ));
        }
        failures
    }

    /// Whether the tile `tile` is dimmed under the spinner of its launch,
    /// `home` being the row before, scrolled as for its first tile.
    pub fn shows_spinner(&self, frame: &Frame, home: &Frame, tile: usize) -> bool {
        let (x, y) = (self.tile_left(tile, 0) + INSET, self.row_middle());
        let brightness = |frame: &Frame| {
            frame
                .colour(x, y)
                .map(|colour| colour.map(u32::from).iter().sum::<u32>())
        };
        brightness(frame) < brightness(home)
    }

    /// Where a finger goes, as fractions of the output's width and height.
    fn place(&self, x: f64, y: f64) -> (f64, f64) {
        (x / self.width, y / self.height)
    }

    /// On the recent row, at a fraction of the output's width.
    pub fn row_place(&self, x: f64) -> (f64, f64) {
        self.place(x * self.width, self.row_middle())
    }

    /// The middle of the first tile of the recent row, scrolled to its start.
    pub fn first_tile(&self) -> (f64, f64) {
        self.place(self.px(MARGIN_X + HOME_TILE / 2.0), self.row_middle())
    }

    /// The middle of the last of `tiles` in the recent row, scrolled to its
    /// end.
    pub fn last_tile(&self, tiles: usize) -> (f64, f64) {
        let left = self.tile_left(tiles - 1, self.first(tiles - 1, tiles));
        self.place(left + self.px(HOME_TILE / 2.0), self.row_middle())
    }

    /// Whether the recent row is scrolled to its start: nothing shows in the
    /// left margin, unlike once it is scrolled.
    pub fn shows_row_start(&self, frame: &Frame) -> bool {
        let y = self.row_middle();
        !frame.draws_in(0.0, y, self.px(MARGIN_X - HOME_TILE_GAP) - INSET, y + 1.0)
    }

    /// Whether the recent row is scrolled to the end of `tiles`: nothing
    /// follows the last one, unlike while there is more.
    pub fn shows_row_end(&self, frame: &Frame, tiles: usize) -> bool {
        let after = self.tile_left(tiles, self.first(tiles - 1, tiles));
        let y = self.row_middle();
        !frame.draws_in(
            after - self.px(HOME_TILE_GAP) + INSET,
            y,
            self.width,
            y + 1.0,
        )
    }

    /// Whether the focused tile is the one at the left margin, wherever the
    /// recent row is scrolled.
    pub fn check_focus_at_margin(&self, frame: &Frame) -> Vec<String> {
        let grown = self.grown(HOME_TILE, TILE_FOCUS_SCALE);
        if self.ringed(frame, self.px(MARGIN_X), self.row_middle(), grown) == Some(true) {
            Vec::new()
        } else {
            vec!["the tile at the margin has no focus ring".to_owned()]
        }
    }

    /// Whether the recent row is without its focus, scrolled out of view.
    pub fn check_no_focus(&self, frame: &Frame) -> Vec<String> {
        let y = self.row_middle();
        if frame.holds(0.0, y, self.width, y + 1.0, FOCUS_RING) {
            vec!["the row shows its focus, scrolled out of view".to_owned()]
        } else {
            Vec::new()
        }
    }

    /// The middle of a hint at the bottom right, counted from the right.
    pub fn hint(&self, frame: &Frame, from_right: usize) -> Option<(f64, f64)> {
        let right = self.width - self.px(MARGIN_X);
        let bottom = self.height - self.px(MARGIN_BOTTOM);
        let ground = frame.colour(right + INSET, bottom)?;
        let gap = self.px(HINT_GAP) - 2.0 * INSET;
        let (mut end, mut start) = (right, right);
        let mut passed = 0;
        let mut x = right;
        while x > 0.0 {
            x -= 1.0;
            if frame.differs_in(x, bottom - self.px(GLYPH_SIZE), x + 1.0, bottom, ground) {
                if start - x > gap {
                    if passed == from_right {
                        break;
                    }
                    passed += 1;
                    end = x;
                }
                start = x;
            }
        }
        (passed == from_right)
            .then(|| self.place((start + end) / 2.0, bottom - self.px(GLYPH_SIZE / 2.0)))
    }

    /// Whether a hint shows at the bottom right.
    pub fn shows_hint(&self, frame: &Frame) -> bool {
        let right = self.width - self.px(MARGIN_X);
        let bottom = self.height - self.px(MARGIN_BOTTOM);
        frame.draws_in(
            right - self.px(LABEL_LINE),
            bottom - self.px(LABEL_LINE),
            right,
            bottom,
        )
    }

    /// The top and bottom of the line of the titles over the tiles, whose
    /// bottom is `space3` above the focus ring.
    fn title_line(&self) -> (f64, f64) {
        let ring = self.row_middle()
            - self.px((HOME_TILE / 2.0 + FOCUS_GAP + FOCUS_RING_WIDTH) * TILE_FOCUS_SCALE);
        let bottom = ring - self.px(SPACE3);
        (bottom - self.px(LABEL_LINE), bottom)
    }

    /// The titles over the tiles: one over the focused tile when `titled`,
    /// which a game without a cover is not, with nothing right above its line,
    /// nor between it and the focus ring, and none over the others.
    pub fn check_title(
        &self,
        frame: &Frame,
        focus: usize,
        tiles: usize,
        titled: bool,
    ) -> Vec<String> {
        let first = self.first(focus, tiles);
        let (top, bottom) = self.title_line();
        let mut failures = Vec::new();
        for tile in 0..tiles {
            let left = self.tile_left(tile, first);
            let right = left + self.px(HOME_TILE);
            let drawn = frame.draws_in(left, top, right, bottom);
            if drawn != (titled && tile == focus) {
                failures.push(format!(
                    "{} title over tile {tile}, focus on {focus}",
                    if drawn { "a" } else { "no" }
                ));
            }
            let gap = self.px(SPACE3) - INSET;
            if frame.draws_in(left, top - gap, right, top - INSET)
                || frame.draws_in(left, bottom + INSET, right, bottom + gap)
            {
                failures.push(format!("the title of tile {tile} is not on its line"));
            }
        }
        failures
    }

    /// Home under a layer that dims it evenly: the tile `focus` has neither
    /// focus ring nor title, so the space around it is one flat colour.
    pub fn check_unfocused(&self, frame: &Frame, focus: usize, tiles: usize) -> Vec<String> {
        let left = self.tile_left(focus, self.first(focus, tiles));
        let y = self.row_middle();
        let gap = left - self.px(HOME_TILE_GAP) / 2.0;
        let Some(background) = frame.colour(gap, y) else {
            return vec![format!("no gap before tile {focus}")];
        };
        let mut failures = Vec::new();
        if frame.differs_in(gap, y, left - self.px(FOCUS_GAP), y + 1.0, background) {
            failures.push(format!("tile {focus} has a focus ring under a layer"));
        }
        let (top, bottom) = self.title_line();
        if frame.differs_in(left, top, left + self.px(HOME_TILE), bottom, background) {
            failures.push(format!("tile {focus} has a title under a layer"));
        }
        failures
    }

    /// Whether home's system row shows: the fill of its first button, between the
    /// button's edge and its icon.
    pub fn shows_system_row(&self, frame: &Frame) -> bool {
        let row = SYSTEM_BUTTONS as f64 * (SYSTEM_BUTTON + SYSTEM_BUTTON_GAP) - SYSTEM_BUTTON_GAP;
        let x = self.width / 2.0 - self.px(row / 2.0) + self.px(SPACE3);
        let y = self.system_row_top() + self.px(SYSTEM_BUTTON / 2.0);
        frame.is_background(x, y) == Some(false)
    }

    /// Whether home shows at any interface size, with no layer over it: the
    /// first button of its system row, on the shape of the row.
    pub fn shows_open_home(&self, frame: &Frame) -> bool {
        let row = SYSTEM_BUTTONS as f64 * (SYSTEM_BUTTON + SYSTEM_BUTTON_GAP) - SYSTEM_BUTTON_GAP;
        let button = self.width / 2.0 - self.px(row / 2.0);
        let y = self.system_row_top() + self.px(SYSTEM_BUTTON / 2.0);
        frame.is(button + self.px(SPACE3), y, BG_ELEVATED) == Some(true)
            && frame.is(button - self.px(SPACE3) + INSET, y, BG_RAISED) == Some(true)
    }

    /// The system row: its buttons on their shape, centred, the one at
    /// `focus` alone focused, with its label under it, and nothing beside
    /// them.
    pub fn check_system_row(&self, frame: &Frame, focus: Option<usize>) -> Vec<String> {
        let top = self.system_row_top();
        let middle = top + self.px(SYSTEM_BUTTON / 2.0);
        let centre = self.width / 2.0;
        let pitch = SYSTEM_BUTTON + SYSTEM_BUTTON_GAP;
        let row = SYSTEM_BUTTONS as f64 * pitch - SYSTEM_BUTTON_GAP;
        let shape = centre - self.px(row / 2.0 + SPACE3);
        let label = top + self.px(SYSTEM_BUTTON + SPACE4);
        let mut failures = Vec::new();
        for index in 0..SYSTEM_BUTTONS {
            let focused = focus == Some(index);
            let button = centre - self.px(row / 2.0) + self.px(index as f64 * pitch);
            let fill = if focused { FOCUS_FILL } else { BG_ELEVATED };
            // Between the button's edge and its icon.
            if frame.is(button + self.px(SPACE3), middle, fill) != Some(true) {
                failures.push(format!(
                    "system button {index} is not as focused: {focused}"
                ));
            }
            let scale = if focused { BUTTON_FOCUS_SCALE } else { 1.0 };
            let grown = self.grown(SYSTEM_BUTTON, scale);
            if self.ringed(frame, button, middle, grown) != Some(focused) {
                failures.push(format!(
                    "the focus ring of system button {index} is not as focused: {focused}"
                ));
            }
            let right = button + self.px(SYSTEM_BUTTON);
            if frame.draws_in(button, label, right, label + self.px(LABEL_LINE)) != focused {
                failures.push(format!(
                    "the label of system button {index} is not as focused: {focused}"
                ));
            }
        }
        // At the end away from the focus: the ring of a button nears its own.
        let (end, side, outwards) = if focus == Some(0) {
            (2.0 * centre - shape, "end", 1.0)
        } else {
            (shape, "start", -1.0)
        };
        if frame.is(end - outwards * INSET, middle, BG_RAISED) != Some(true)
            || frame.is_background(end + outwards * INSET, middle) != Some(true)
        {
            failures.push(format!(
                "the shape of the system row does not {side} at x = {end:.0}"
            ));
        }
        let beside = self.px(SYSTEM_BUTTON + SPACE3 + INSET);
        for (left, right) in [
            (shape - beside, shape - INSET),
            (2.0 * centre - shape + INSET, 2.0 * centre - shape + beside),
        ] {
            if frame.draws_in(left, top, right, top + self.px(SYSTEM_BUTTON)) {
                failures.push("something stands beside the system row".to_owned());
            }
        }
        failures
    }

    /// Whether the Import screen shows its `step`th step of three, from 0,
    /// with no layer over it.
    pub fn shows_import_step(&self, frame: &Frame, step: usize) -> bool {
        let middle = self.height - self.px(MARGIN_BOTTOM + LABEL_LINE / 2.0);
        let mut left = MARGIN_X;
        (0..IMPORT_STEPS).all(|index| {
            let current = index == step;
            let width = if current { STEP_DOT_ACTIVE } else { STEP_DOT };
            let dot = self.px(left + width / 2.0);
            left += width + STEP_DOT;
            frame.is_background(dot, middle) == Some(false)
                && frame.is(dot, middle, FOCUS_FILL) == Some(current)
        })
    }

    /// Whether the cover of the game being imported, in two halves of one
    /// colour each, fills its tile at the start of the control column.
    pub fn shows_imported_cover(&self, frame: &Frame, halves: [[u8; 3]; 2]) -> bool {
        let left = self.width / 2.0 + self.px(STAGE_CONTROL_OFFSET) + INSET;
        let right = left + self.px(PANEL_ART) - 2.0 * INSET;
        (0..frame.height).map(f64::from).any(|y| {
            [left, right]
                .into_iter()
                .zip(halves)
                .all(|(x, half)| frame.is(x, y, half) == Some(true))
        })
    }

    /// The left edge of the Settings sections, and that of the rows.
    fn settings_lefts(&self) -> (f64, f64) {
        let sections = MARGIN_X - ROW_PADDING;
        let rows = sections + SETTINGS_NAV_WIDTH + ROW_PADDING + SPACE5;
        (self.px(sections), self.px(rows))
    }

    /// The top of each row of Display on a console without a second display:
    /// Interface size level with the first section, Reduced motion, Screen off
    /// after, then the header of "Game picture" and its rows.
    fn display_tops(&self) -> [f64; DISPLAY_ROWS] {
        let picture = CONTENT_TOP + 3.0 * ROW_HEIGHT + SPACE4 + CAPTION_LINE + SPACE2;
        [
            CONTENT_TOP,
            CONTENT_TOP + ROW_HEIGHT,
            CONTENT_TOP + 2.0 * ROW_HEIGHT,
            picture,
            picture + ROW_HEIGHT,
            picture + 2.0 * ROW_HEIGHT,
        ]
        .map(|top| self.px(top))
    }

    /// Whether the Settings screen shows, with no layer over it: one of its
    /// sections is filled.
    pub fn shows_settings(&self, frame: &Frame) -> bool {
        (0..SETTINGS_SECTIONS).any(|section| self.section_fill(frame, section) == Some(true))
    }

    /// Whether a section is filled, as the selected one is.
    fn section_fill(&self, frame: &Frame, section: usize) -> Option<bool> {
        let (left, _) = self.settings_lefts();
        let middle = self.px(CONTENT_TOP + (section as f64 + 0.5) * ROW_HEIGHT);
        frame.is(left + self.px(RADIUS_MEDIUM), middle, BG_ELEVATED)
    }

    /// Whether a row that starts at `(left, top)` has the frame of focus,
    /// between its corner and its label.
    fn framed(&self, frame: &Frame, left: f64, top: f64) -> Option<bool> {
        let edge = top + self.px(FOCUS_FRAME_WIDTH / 2.0);
        frame.is(left + self.px(ROW_PADDING), edge, FOCUS_RING)
    }

    /// The sections, `selected` alone filled, and framed only when `focused`.
    pub fn check_sections(&self, frame: &Frame, selected: usize, focused: bool) -> Vec<String> {
        let (left, _) = self.settings_lefts();
        let mut failures = Vec::new();
        for section in 0..SETTINGS_SECTIONS {
            let is_selected = section == selected;
            if self.section_fill(frame, section) != Some(is_selected) {
                failures.push(format!(
                    "section {section} is not as {selected} is selected"
                ));
            }
            let top = self.px(CONTENT_TOP + section as f64 * ROW_HEIGHT);
            if self.framed(frame, left, top) != Some(is_selected && focused) {
                failures.push(format!(
                    "the frame of section {section} is not as focused: {focused}"
                ));
            }
        }
        failures
    }

    /// The rows of Display, in their places, `focused` alone framed, with
    /// its description at the bottom of the column.
    pub fn check_display_rows(&self, frame: &Frame, focused: Option<usize>) -> Vec<String> {
        self.check_settings_rows(frame, &self.display_tops(), focused)
    }

    /// The rows of Language and region, as those of Display.
    pub fn check_region_rows(&self, frame: &Frame, focused: Option<usize>) -> Vec<String> {
        let tops: Vec<f64> = (0..REGION_ROWS)
            .map(|row| self.px(CONTENT_TOP + row as f64 * ROW_HEIGHT))
            .collect();
        self.check_settings_rows(frame, &tops, focused)
    }

    fn check_settings_rows(
        &self,
        frame: &Frame,
        tops: &[f64],
        focused: Option<usize>,
    ) -> Vec<String> {
        let (_, left) = self.settings_lefts();
        let right = self.width - self.px(MARGIN_X);
        let mut failures = Vec::new();
        for (row, &top) in tops.iter().enumerate() {
            let is_focused = focused == Some(row);
            if self.framed(frame, left, top) != Some(is_focused) {
                failures.push(format!(
                    "the frame of row {row} is not as focus on {focused:?}"
                ));
            }
            let fill = if is_focused { BG_ELEVATED } else { BG_BASE };
            let inside = self.px(FOCUS_FRAME_WIDTH) + INSET;
            let (top, bottom) = (top + inside, top + self.px(ROW_HEIGHT) - inside);
            let label = left + self.px(ROW_PADDING);
            let end = right - self.px(ROW_PADDING);
            if !frame.differs_in(label, top, label + self.px(ICON_ROW), bottom, fill) {
                failures.push(format!("row {row} has no label"));
            }
            if !frame.differs_in(end - self.px(ICON_ROW), top, end, bottom, fill) {
                failures.push(format!("row {row} shows no value"));
            }
        }
        let bottom = self.height - self.px(DESCRIPTION_BOTTOM);
        let described = frame.draws_in(left, bottom - self.px(BODY_LINE), right, bottom);
        if described != focused.is_some() {
            failures.push(format!("the description is not as focus on {focused:?}"));
        }
        failures
    }

    /// Whether the last row of a column that may scroll has the focus: its
    /// frame, whole, clear of its description.
    pub fn check_last_row(&self, frame: &Frame) -> Vec<String> {
        let (_, left) = self.settings_lefts();
        let x = left + self.px(ROW_PADDING);
        let end = self.height - self.px(DESCRIPTION_BOTTOM + BODY_LINE + SPACE4);
        let edges: Vec<usize> = (0..self.height as usize)
            .filter(|&y| frame.is(x, y as f64, FOCUS_RING) == Some(true))
            .collect();
        let (Some(&top), Some(&bottom)) = (edges.first(), edges.last()) else {
            return vec!["no row has the focus".to_owned()];
        };
        let height = (bottom - top) as f64;
        if (height - self.px(ROW_HEIGHT)).abs() > INSET || bottom as f64 > end {
            return vec![format!("the last row, from {top} to {bottom}, is cut")];
        }
        Vec::new()
    }

    /// Whether About shows: its name at the top of the column, its first row
    /// under it, and no focus.
    pub fn shows_about(&self, frame: &Frame) -> bool {
        let (_, left) = self.settings_lefts();
        let label = left + self.px(ROW_PADDING);
        let name = self.px(CONTENT_TOP);
        let row = name + self.px(HEADING_LINE + SPACE4);
        let right = self.width - self.px(MARGIN_X);
        frame.draws_in(label, name, right, name + self.px(HEADING_LINE))
            && frame.draws_in(label, row, right, row + self.px(ROW_HEIGHT))
            && !frame.draws_in(left, name, label - INSET, row + self.px(ROW_HEIGHT))
    }

    /// Whether a stage shows: text on its left, and neither the sections of
    /// Settings nor a scrim.
    pub fn shows_stage(&self, frame: &Frame) -> bool {
        let controls = self.width / 2.0 + self.px(STAGE_CONTROL_OFFSET);
        let (top, bottom) = (self.px(CONTENT_TOP), self.px(CONTENT_BOTTOM));
        !self.shows_settings(frame)
            && frame.lines_in(self.px(MARGIN_X), top, controls - INSET, bottom, BG_BASE) >= 2
    }

    /// The stage that pairs a controller, once it lists `devices`: between its
    /// header and the state of the search.
    pub fn shows_found_devices(&self, frame: &Frame, devices: usize) -> bool {
        let controls = self.width / 2.0 + self.px(STAGE_CONTROL_OFFSET);
        let right = self.width - self.px(MARGIN_X);
        let (top, bottom) = (self.px(CONTENT_TOP), self.px(CONTENT_BOTTOM));
        self.shows_stage(frame)
            && frame.lines_in(controls, top, right, bottom, BG_BASE) == devices + 2
    }

    /// A stage of two buttons: the title in the left column, the buttons
    /// stacked in the right one, both centred between the status bar and the
    /// hints, the button `focused` inverted.
    pub fn check_stage(&self, frame: &Frame, focused: usize) -> Vec<String> {
        let mut failures = Vec::new();
        let middle = self.px((CONTENT_TOP + CONTENT_BOTTOM) / 2.0);
        let left = self.px(MARGIN_X);
        let controls = self.width / 2.0 + self.px(STAGE_CONTROL_OFFSET);
        let (top, bottom) = (self.px(CONTENT_TOP), self.px(CONTENT_BOTTOM));
        if frame.lines_in(left, top, controls - INSET, bottom, BG_BASE) < 2 {
            failures.push("the stage has no title and body on its left".to_owned());
        }
        let step = self.px((BUTTON_HEIGHT + SPACE3) / 2.0);
        for (button, y) in [middle - step, middle + step].into_iter().enumerate() {
            // Left of the label, past the round end.
            let x = controls + self.px(BUTTON_HEIGHT / 2.0);
            let end = controls + self.px(BUTTON_STACK_WIDTH);
            if frame.is(x, y, FOCUS_FILL) != Some(button == focused)
                || frame.is_background(x, y) != Some(false)
                || frame.is_background(controls - INSET, y) != Some(true)
                || frame.is_background(end + INSET, y) != Some(true)
            {
                failures.push(format!("button {button} of the stage is not in its place"));
            }
            if !frame.labels_button(controls, end, y) {
                failures.push(format!("button {button} of the stage has no label"));
            }
        }
        failures
    }

    /// A dialog of two buttons centred on the screen, the button `focused`
    /// inverted, over a scrim.
    pub fn check_dialog(&self, frame: &Frame, focused: usize) -> Vec<String> {
        let mut failures = Vec::new();
        let (middle, half) = (self.width / 2.0, self.px(DIALOG_WIDTH / 2.0));
        let rows: Vec<usize> = (0..self.height as usize)
            .filter(|&y| frame.is(middle, y as f64, BG_ELEVATED) == Some(true))
            .collect();
        let (Some(&top), Some(&bottom)) = (rows.first(), rows.last()) else {
            return vec!["no dialog shows".to_owned()];
        };
        if ((top + bottom + 1) as f64 / 2.0 - self.height / 2.0).abs() > INSET {
            failures.push(format!(
                "the dialog, from {top} to {bottom}, is not centred"
            ));
        }
        let y = bottom as f64 - self.px(SPACE6 + BUTTON_HEIGHT / 2.0);
        let inside = self.px(SPACE6 + BUTTON_HEIGHT / 2.0);
        let (left, right) = (middle - half, middle + half);
        let text_bottom = bottom as f64 - self.px(SPACE6 + BUTTON_HEIGHT) - INSET;
        let text = frame.lines_in(
            left + self.px(SPACE6),
            top as f64 + self.px(SPACE6 / 2.0),
            right - self.px(SPACE6),
            text_bottom,
            BG_ELEVATED,
        );
        if text < 2 {
            failures.push("the dialog has no title and body".to_owned());
        }
        for (button, x) in [left + inside, right - inside].into_iter().enumerate() {
            if frame.is(x, y, FOCUS_FILL) != Some(button == focused)
                || frame.is(x, y, BG_ELEVATED) != Some(false)
            {
                failures.push(format!("button {button} of the dialog is not in its place"));
            }
            let start = left + self.px(SPACE6) + button as f64 * (middle - left - self.px(SPACE6));
            if !frame.labels_button(start, start + middle - left - self.px(SPACE6), y) {
                failures.push(format!("button {button} of the dialog has no label"));
            }
        }
        for x in [middle - half - INSET, middle + half + INSET] {
            if frame.is(x, y, BG_ELEVATED) != Some(false)
                || frame.is_background(x, y) != Some(false)
            {
                failures.push(format!("no scrim beside the dialog at x = {x:.0}"));
            }
        }
        failures
    }

    /// Whether a page of Settings with a list under its name shows, its `row`th
    /// row focused.
    pub fn shows_settings_list(&self, frame: &Frame, row: usize) -> bool {
        let (_, left) = self.settings_lefts();
        let top = self.px(CONTENT_TOP + HEADING_LINE + SPACE4 + row as f64 * ROW_HEIGHT);
        self.shows_settings(frame) && self.framed(frame, left, top) == Some(true)
    }

    /// Whether the first row of such a page is being edited: the part that
    /// changes is filled, higher than its text.
    pub fn edits_settings_list(&self, frame: &Frame) -> bool {
        let (_, left) = self.settings_lefts();
        let middle = CONTENT_TOP + HEADING_LINE + SPACE4 + ROW_HEIGHT / 2.0;
        let over_the_text = self.px(middle - BODY_LINE / 2.0);
        let right = self.width - self.px(MARGIN_X);
        self.shows_settings_list(frame, 0)
            && (left as usize + INSET as usize..(right - INSET) as usize)
                .any(|x| frame.is(x as f64, over_the_text, FOCUS_FILL) == Some(true))
    }

    /// The controllers stand at the bottom left: the controller icon, then
    /// one player dot for each stand-in controller, and no more.
    pub fn check_controllers(&self, frame: &Frame) -> Vec<String> {
        let middle = self.height - self.px(MARGIN_BOTTOM + ICON_SIZE / 2.0);
        let left = self.px(MARGIN_X);
        let half = self.px(ICON_SIZE / 2.0);
        let mut failures = Vec::new();
        if !frame.draws_in(left, middle - half, left + 2.0 * half, middle + half) {
            failures.push(format!("no controller icon at y = {middle:.0}"));
        }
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

    /// The profile button at the left of the status bar, as high as it, with
    /// its focus ring and the profile's name beside it only when `focused`.
    pub fn check_profile_button(&self, frame: &Frame, focused: bool) -> Vec<String> {
        let (left, top) = (self.px(MARGIN_X), self.px(MARGIN_TOP));
        let bottom = top + self.px(STATUS_BAR_HEIGHT);
        let right = left + self.px(STATUS_BAR_HEIGHT);
        let middle = (top + bottom) / 2.0;
        let mut failures = Vec::new();
        if [left + INSET, right - INSET]
            .into_iter()
            .any(|x| frame.is_background(x, middle) != Some(false))
        {
            failures.push("no profile button at the left of the status bar".to_owned());
        }
        let scale = if focused { BUTTON_FOCUS_SCALE } else { 1.0 };
        let grown = self.grown(STATUS_BAR_HEIGHT, scale);
        if self.ringed(frame, left, middle, grown) != Some(focused) {
            failures.push(format!(
                "the focus ring of the profile button is not as focused: {focused}"
            ));
        }
        let name = right + self.px(FOCUS_GAP + FOCUS_RING_WIDTH) + INSET;
        if frame.draws_in(name, top, self.width / 2.0, bottom) != focused {
            failures.push(format!("the profile's name is not as focused: {focused}"));
        }
        failures
    }

    /// The width of a column of a profile, with `available` to share.
    fn profile_tile(&self, available: f64) -> f64 {
        let gaps = (PROFILES_IN_ROW - 1.0) * self.profile_gap();
        let shared = ((available - gaps) / PROFILES_IN_ROW).floor();
        self.px(PROFILE_TILE).round().min(shared)
    }

    fn profile_gap(&self) -> f64 {
        self.px(PROFILE_TILE_GAP).round()
    }

    /// What a column of a profile, `tile` wide, leaves on each side of its
    /// disc: room for the focus ring and for the size it grows to.
    fn profile_ring_room(&self, tile: f64) -> f64 {
        (self.px(FOCUS_GAP + FOCUS_RING_WIDTH) + tile * (TILE_FOCUS_SCALE - 1.0) / 2.0).ceil()
    }

    /// A row of `tiles` columns `tile` wide from `(left, top)`, over
    /// `surface`: each its disc, with a name under it, the disc `focused`
    /// alone with the focus ring, and nothing drawn beside them.
    fn check_profile_row(
        &self,
        frame: &Frame,
        (left, top): (f64, f64),
        tile: f64,
        tiles: usize,
        focused: usize,
        surface: [u8; 3],
    ) -> Vec<String> {
        let ring = self.profile_ring_room(tile);
        let disc = tile - 2.0 * ring;
        let middle = top + disc / 2.0;
        let name = top + disc + self.px(SPACE3);
        let gap = self.profile_gap();
        let past = disc * (TILE_FOCUS_SCALE - 1.0) / 2.0;
        let mut failures = Vec::new();
        for index in 0..tiles {
            let column = left + index as f64 * (tile + gap);
            let edges = [column + ring + INSET, column + ring + disc - INSET];
            if edges
                .into_iter()
                .any(|x| frame.is(x, middle, surface) != Some(false))
            {
                failures.push(format!("no disc of profile {index} at x = {column:.0}"));
            }
            let grown = if index == focused {
                (past, TILE_FOCUS_SCALE)
            } else {
                (0.0, 1.0)
            };
            if self.ringed(frame, column + ring, middle, grown) != Some(index == focused) {
                failures.push(format!(
                    "the focus ring of profile {index} is not as focus on {focused}"
                ));
            }
            if !frame.differs_in(
                column,
                name,
                column + tile,
                name + self.px(LABEL_LINE),
                surface,
            ) {
                failures.push(format!("profile {index} has no name"));
            }
        }
        let end = left + tiles as f64 * (tile + gap) - gap;
        for (from, to) in [(left - gap, left - 1.0), (end + 1.0, end + gap)] {
            if frame.differs_in(from, top, to, name, surface) {
                failures.push("something stands beside the profiles".to_owned());
            }
        }
        failures
    }

    /// Profiles, of `profiles` and "Add a profile", focus on `focused`: one
    /// row, centred between the status bar and the hints.
    pub fn check_profiles(&self, frame: &Frame, profiles: usize, focused: usize) -> Vec<String> {
        let tiles = profiles + 1;
        let tile = self.profile_tile(self.width - 2.0 * self.px(MARGIN_X));
        let gap = self.profile_gap();
        let row = tiles as f64 * (tile + gap) - gap;
        let disc = tile - 2.0 * self.profile_ring_room(tile);
        let height = disc + self.px(SPACE3) + 2.0 * self.line(LABEL_LINE);
        let bottom = self.height - self.px(DESCRIPTION_BOTTOM);
        let top = (self.px(CONTENT_TOP) + bottom - height) / 2.0;
        let left = (self.width - row) / 2.0;
        self.check_profile_row(frame, (left, top), tile, tiles, focused, BG_BASE)
    }

    /// "Who's playing?" over home, of `profiles`, focus on `focused`.
    pub fn check_who_plays(&self, frame: &Frame, profiles: usize, focused: usize) -> Vec<String> {
        self.check_who_plays_at(self.width / 2.0, frame, profiles, focused)
    }

    /// As [`Home::check_who_plays`], beside the options of a game.
    pub fn check_who_plays_beside_options(
        &self,
        frame: &Frame,
        profiles: usize,
        focused: usize,
    ) -> Vec<String> {
        let centre = (self.width + self.px(OVERLAY_PANEL_WIDTH)) / 2.0;
        let mut failures = self.check_who_plays_at(centre, frame, profiles, focused);
        if !self.shows_options_dialog(frame) {
            failures.push("the options of the game are not under Who's playing?".to_owned());
        }
        failures
    }

    /// A card centred on `centre`, as wide as its row and its padding, three
    /// columns at least, with the art, a title and the game's over the row.
    fn check_who_plays_at(
        &self,
        centre: f64,
        frame: &Frame,
        profiles: usize,
        focused: usize,
    ) -> Vec<String> {
        let padding = self.px(SPACE6);
        let tile = self.profile_tile(self.width - 2.0 * self.px(MARGIN_X) - 2.0 * padding);
        let ring = self.profile_ring_room(tile);
        let gap = self.profile_gap();
        let row = profiles as f64 * (tile + gap) - gap;
        let card = row.max(3.0 * (tile + gap) - gap) - 2.0 * ring + 2.0 * padding;
        let art = self.px(DIALOG_ART);
        let names = self.px(SPACE3) + self.line(LABEL_LINE);
        let height = 2.0 * padding + art + padding + tile - 2.0 * ring + names;
        let (left, top) = (centre - card / 2.0, (self.height - height) / 2.0);
        let mut failures = Vec::new();
        let middle = self.height / 2.0;
        for (x, inside) in [
            (left - INSET, false),
            (left + INSET, true),
            (left + card - INSET, true),
            (left + card + INSET, false),
        ] {
            if frame.is(x, middle, BG_ELEVATED) != Some(inside) {
                failures.push(format!("the card of Who's playing? is not {card:.0} wide"));
            }
        }
        for (y, inside) in [
            (top - INSET, false),
            (top + INSET, true),
            (top + height - INSET, true),
            (top + height + INSET, false),
        ] {
            if frame.is(centre, y, BG_ELEVATED) != Some(inside) {
                failures.push(format!(
                    "the card of Who's playing? is not {height:.0} high"
                ));
            }
        }
        let (header, picture) = (top + padding, left + padding);
        for x in [picture + INSET, picture + art - INSET] {
            if frame.is(x, header + art / 2.0, BG_ELEVATED) != Some(false) {
                failures.push("the art of the game is missing in Who's playing?".to_owned());
            }
        }
        let text = picture + art + self.px(SPACE4);
        let (title, subtitle) = (self.line(TITLE_LINE), self.line(LABEL_LINE));
        let first = header + (art - title - subtitle) / 2.0;
        for (line, height) in [(first, title), (first + title, subtitle)] {
            let end = text + self.px(HOME_TILE);
            if !frame.differs_in(text, line, end, line + height, BG_ELEVATED) {
                failures.push("a title of Who's playing? is missing".to_owned());
            }
        }
        let tiles = (centre - row / 2.0, header + art + padding);
        failures.extend(self.check_profile_row(frame, tiles, tile, profiles, focused, BG_ELEVATED));
        failures
    }

    /// Text entry: the field alone in the middle of its line, with the
    /// keyboard as wide as the margins allow under it. A narrow output makes
    /// the field narrower: it is looked for halfway to its right end, past a
    /// short text.
    pub fn shows_text_entry(&self, frame: &Frame) -> bool {
        let bottom = self.height - self.px(DESCRIPTION_BOTTOM);
        let top = self.px(CONTENT_TOP);
        let keyboard = self
            .px(KEYBOARD_MAX_HEIGHT)
            .min(bottom - top - self.px(TEXT_FIELD_ZONE));
        let field = (top + bottom - keyboard) / 2.0;
        let middle = self.width / 2.0;
        let key = bottom - keyboard / 10.0;
        frame.is(middle + self.px(TEXT_FIELD_WIDTH / 4.0), field, BG_RAISED) == Some(true)
            && frame.is_background(self.px(MARGIN_X) + INSET, field) == Some(true)
            && frame.is_background(middle, key) == Some(false)
    }

    /// The page of a profile, its first row focused: the row's frame, and the
    /// picture on the right half.
    pub fn check_profile_page(&self, frame: &Frame) -> Vec<String> {
        let mut failures = Vec::new();
        let row = self.px(CONTENT_TOP + SPACE4) + self.line(TITLE_LINE);
        if self.framed(frame, self.px(MARGIN_X), row) != Some(true) {
            failures.push("the first row of the profile's page is not framed".to_owned());
        }
        let left = self.width / 2.0 + self.px(SPACE5);
        let middle = self.px(CONTENT_TOP + PROFILE_AVATAR / 2.0);
        for (x, inside) in [
            (left - INSET, false),
            (left + INSET, true),
            (left + self.px(PROFILE_AVATAR) - INSET, true),
            (left + self.px(PROFILE_AVATAR) + INSET, false),
        ] {
            if frame.is_background(x, middle) != Some(!inside) {
                failures.push(format!("the profile's picture does not end at x = {x:.0}"));
            }
        }
        failures
    }

    /// Where the pill of the active tab starts, on the line just above the
    /// labels; nothing when none is active, or several are.
    fn active_tab(&self, frame: &Frame) -> Option<f64> {
        let y = self.px(TAB_BAR_TOP + TAB_PADDING_Y);
        let edge = self.px(MARGIN_X + ICON_SIZE);
        let is_pill = |&x: &u32| frame.is(f64::from(x), y, BG_ELEVATED) == Some(true);
        let mut pixels = edge as u32..(self.width - edge) as u32;
        let start = pixels.find(is_pill)?;
        pixels.by_ref().take_while(is_pill).for_each(drop);
        (!pixels.any(|x| is_pill(&x))).then_some(f64::from(start))
    }

    /// The pictures to choose from, on their first tab or on another, focus on
    /// the first: one tab is active, and the row of discs spans the margins.
    pub fn check_pictures(&self, frame: &Frame, first_tab: bool) -> Vec<String> {
        let room = self.width / self.unit - 2.0 * MARGIN_X + AVATAR_GAP;
        let columns = (room / (AVATAR_TILE + AVATAR_GAP)).floor().max(1.0);
        let gap = self.px(AVATAR_GAP);
        let span = self.width - 2.0 * self.px(MARGIN_X);
        let tile = (span - (columns - 1.0) * gap) / columns;
        let middle = self.px(TABBED_CONTENT_TOP) + tile / 2.0;
        let mut failures = Vec::new();
        // The pill's corners cut its line short, by less than their radius.
        let first_end = self.px(MARGIN_X + ICON_SIZE + SPACE3 + LABEL_LINE);
        match self.active_tab(frame) {
            None => failures.push("not one tab is active".to_owned()),
            Some(start) if (start < first_end) != first_tab => {
                failures.push(format!("the active tab starts at x = {start:.0}"));
            }
            Some(_) => {}
        }
        for column in 0..columns as usize {
            let left = self.px(MARGIN_X) + column as f64 * (tile + gap);
            if [left + INSET, left + tile - INSET]
                .into_iter()
                .any(|x| frame.is_background(x, middle) != Some(false))
            {
                failures.push(format!("no picture {column} at x = {left:.0}"));
            }
            let grown = if column == 0 {
                (tile * (TILE_FOCUS_SCALE - 1.0) / 2.0, TILE_FOCUS_SCALE)
            } else {
                (0.0, 1.0)
            };
            if self.ringed(frame, left, middle, grown) != Some(column == 0) {
                failures.push(format!(
                    "the focus ring of picture {column} is not as focus on the first"
                ));
            }
        }
        failures
    }

    /// Whether the place of the time, at the right of the status bar, has
    /// anything but `background`.
    fn draws_time(&self, frame: &Frame, background: [u8; 3]) -> bool {
        let top = self.px(MARGIN_TOP);
        frame.differs_in(
            self.width - self.px(OVERLAY_PANEL_WIDTH / 2.0),
            top,
            self.width,
            top + self.px(STATUS_BAR_HEIGHT),
            background,
        )
    }

    /// The status bar shows the time on home, and nothing at its place on any
    /// other screen.
    pub fn check_time(&self, frame: &Frame, on_home: bool) -> Vec<String> {
        match (on_home, self.draws_time(frame, BG_BASE)) {
            (true, false) => vec!["no time in the status bar of home".to_owned()],
            (false, true) => {
                vec!["the right of a status bar other than home's draws something".to_owned()]
            }
            _ => Vec::new(),
        }
    }

    /// Quick access shows the time where home does.
    pub fn check_menu_time(&self, frame: &Frame) -> Vec<String> {
        if self.draws_time(frame, BG_RAISED) {
            Vec::new()
        } else {
            vec!["no time in quick access".to_owned()]
        }
    }

    /// Whether the library is open: its grid's first cell is drawn under
    /// the status bar, where home has nothing.
    pub fn shows_library(&self, frame: &Frame) -> bool {
        let top = self.px(MARGIN_TOP + STATUS_BAR_HEIGHT + SPACE6 + RADIUS_LARGE);
        frame.is_background(self.px(MARGIN_X + RADIUS_LARGE), top) == Some(false)
    }

    /// The title of the library's focused game, at the left of the line of
    /// the hints.
    pub fn check_library_title(&self, frame: &Frame) -> Vec<String> {
        let left = self.px(MARGIN_X);
        let bottom = self.height - self.px(MARGIN_BOTTOM);
        if frame.differs_in(
            left,
            bottom - self.px(GLYPH_SIZE),
            left + self.px(LIBRARY_TILE),
            bottom,
            BG_BASE,
        ) {
            Vec::new()
        } else {
            vec!["no title for the library's focused game".to_owned()]
        }
    }

    /// The columns of the library.
    pub fn library_columns(&self) -> usize {
        let room = self.width / self.unit - 2.0 * MARGIN_X + LIBRARY_GAP;
        (room / (LIBRARY_TILE + LIBRARY_GAP)).floor().max(1.0) as usize
    }

    /// The left edge of the last tile of the library's first row, and the
    /// middle of that row.
    fn library_row_end(&self) -> (f64, f64, f64) {
        let gap = self.px(LIBRARY_GAP);
        let columns = self.library_columns() as f64;
        let right = self.width - self.px(MARGIN_X);
        let tile = (right - self.px(MARGIN_X) - (columns - 1.0) * gap) / columns;
        let top = self.px(MARGIN_TOP + STATUS_BAR_HEIGHT + SPACE6);
        (right - tile, top + tile / 2.0, tile)
    }

    /// Whether the last tile of the library's first row has the focus ring.
    pub fn library_row_end_ringed(&self, frame: &Frame) -> bool {
        let (left, y, tile) = self.library_row_end();
        let grown = (tile * (TILE_FOCUS_SCALE - 1.0) / 2.0, TILE_FOCUS_SCALE);
        self.ringed(frame, left, y, grown) == Some(true)
    }

    /// The library under a layer that dims it evenly: its first tile, focused
    /// before, has no focus ring.
    pub fn check_library_unfocused(&self, frame: &Frame) -> Vec<String> {
        let left = self.px(MARGIN_X);
        let (_, y, _) = self.library_row_end();
        let margin = left / 2.0;
        match frame.colour(margin, y) {
            Some(background)
                if !frame.differs_in(margin, y, left - self.px(FOCUS_GAP), y + 1.0, background) =>
            {
                Vec::new()
            }
            _ => vec!["the library has a focus ring under a layer".to_owned()],
        }
    }

    /// Whether the level indicator shows, whole, a level between 0 and half:
    /// its bar over the status bar's right group, with its icon, its track
    /// filled from the left, and its value.
    pub fn shows_level_indicator(&self, frame: &Frame) -> bool {
        let right = self.width - self.px(MARGIN_X);
        let left = right - self.px(LEVEL_INDICATOR_WIDTH);
        let top = self.px(MARGIN_TOP);
        let bottom = top + self.px(NOTICE_HEIGHT);
        let middle = (top + bottom) / 2.0;
        let icon = left + self.px(SPACE4);
        let track = icon + self.px(ICON_SIZE + SPACE3);
        let value = right - self.px(SPACE4 + SLIDER_VALUE_WIDTH);
        let round = self.px(SLIDER_TRACK / 2.0);
        // Past the fill; the track ends sooner where the word for a muted sound
        // is wider than the value.
        let empty = track + 0.7 * (value - track);
        frame.is(left - INSET, middle, BG_ELEVATED) == Some(false)
            && frame.is(right + INSET, middle, BG_ELEVATED) == Some(false)
            && frame.is((left + right) / 2.0, bottom + INSET, BG_ELEVATED) == Some(false)
            && frame.is(left + INSET, middle, BG_ELEVATED) == Some(true)
            && frame.is(right - INSET, middle, BG_ELEVATED) == Some(true)
            && frame.differs_in(
                icon,
                top + INSET,
                icon + self.px(ICON_SIZE),
                bottom - INSET,
                BG_ELEVATED,
            )
            && frame.is(track + round, middle, ACCENT) == Some(true)
            && frame.is(empty, middle, ACCENT) == Some(false)
            && frame.is(empty, middle, BG_ELEVATED) == Some(false)
            && frame.differs_in(
                value + INSET,
                top + INSET,
                right - self.px(SPACE4),
                bottom - INSET,
                BG_ELEVATED,
            )
    }

    /// Whether a notice stands at the top right: its background is all there
    /// is in the padding at its right end.
    pub fn shows_a_notice(&self, frame: &Frame) -> bool {
        let right = self.width - self.px(MARGIN_X);
        let middle = self.px(MARGIN_TOP + NOTICE_HEIGHT / 2.0);
        frame.is(right - self.px(SPACE4 / 2.0), middle, BG_ELEVATED) == Some(true)
    }

    /// Whether a notice shows with its icon in `tone`.
    pub fn shows_notice(&self, frame: &Frame, tone: [u8; 3]) -> bool {
        let top = self.px(MARGIN_TOP);
        self.shows_a_notice(frame)
            && frame.holds(
                self.width / 2.0,
                top,
                self.width - self.px(MARGIN_X),
                top + self.px(NOTICE_HEIGHT),
                tone,
            )
    }

    /// The battery and the time stand apart at the right of the status bar,
    /// and the time ends at the margin.
    pub fn check_status(&self, frame: &Frame) -> Vec<String> {
        let top = self.px(MARGIN_TOP);
        let bottom = top + self.px(STATUS_BAR_HEIGHT);
        let right = self.width - self.px(MARGIN_X);
        let gap = self.px(SPACE5) - 2.0 * INSET;
        let mut failures = Vec::new();
        if frame.draws_in(right + INSET, top, self.width, bottom) {
            failures.push("the status bar passes the right margin".to_owned());
        }
        let drawn: Vec<bool> = (0..(self.width / 2.0) as u32)
            .map(|x| right - f64::from(x))
            .map(|x| frame.draws_in(x, top, x + 1.0, bottom))
            .collect();
        let groups = drawn
            .split(|drawn| *drawn)
            .filter(|empty| empty.len() as f64 >= gap)
            .count();
        // Between the two, and left of the battery.
        if groups != 2 {
            failures.push(format!(
                "{groups} gaps in the status bar instead of one before the battery and one after"
            ));
        }
        failures
    }

    /// The quick access panel above its header, where every screen under it
    /// has its background.
    fn panel_colour(&self, frame: &Frame) -> Option<[u8; 3]> {
        let x = self.width - self.px(OVERLAY_PANEL_WIDTH / 2.0);
        frame.colour(x, self.px(MARGIN_TOP) / 2.0)
    }

    /// Whether quick access shows, with no dialog over it.
    pub fn shows_menu(&self, frame: &Frame) -> bool {
        self.panel_colour(frame) == Some(BG_RAISED)
    }

    /// Whether quick access shows over a game, at rest on `focused`.
    pub fn shows_menu_entry(&self, frame: &Frame, focused: usize) -> bool {
        let tops = self.menu_tops();
        self.shows_menu(frame)
            && self
                .check_entries(frame, "quick access", self.menu_left(), &tops, focused)
                .is_empty()
    }

    /// Whether the game goes on under quick access since `earlier`: something
    /// moved left of the panel.
    pub fn shows_menu_over_running_game(&self, frame: &Frame, earlier: &Frame) -> bool {
        let right = self.width - self.px(OVERLAY_PANEL_WIDTH);
        self.shows_menu(frame) && frame.moved_in(earlier, 0.0, 0.0, right, self.height)
    }

    /// Whether a dialog shows over quick access over a game: its scrim dims
    /// the panel, and no entry shows focus.
    pub fn shows_menu_dialog(&self, frame: &Frame) -> bool {
        self.panel_colour(frame) == Some(under_scrim(BG_RAISED)) && self.menu_unfocused(frame)
    }

    /// The options panel above its header.
    fn options_colour(&self, frame: &Frame) -> Option<[u8; 3]> {
        frame.colour(
            self.px(OVERLAY_PANEL_WIDTH / 2.0),
            self.px(MARGIN_TOP) / 2.0,
        )
    }

    /// Whether the options of a game show, with no dialog over them.
    pub fn shows_options(&self, frame: &Frame) -> bool {
        self.options_colour(frame) == Some(BG_RAISED)
    }

    /// Whether a dialog shows over the options of a game.
    pub fn shows_options_dialog(&self, frame: &Frame) -> bool {
        self.options_colour(frame) == Some(under_scrim(BG_RAISED))
    }

    /// Whether the details of a game show: its title and first row at the
    /// left, its art against the right margin, and no focus.
    pub fn shows_details(&self, frame: &Frame) -> bool {
        let top = self.px(CONTENT_TOP);
        let row = top + self.px(TITLE_LINE + SPACE4);
        let left = self.px(MARGIN_X);
        let label = left + self.px(ROW_PADDING);
        let middle = self.width / 2.0;
        let art = self.width - self.px(MARGIN_X);
        let inside = top + self.px(RADIUS_LARGE);
        frame.draws_in(label, top, middle, top + self.px(TITLE_LINE))
            && frame.draws_in(label, row, middle, row + self.px(ROW_HEIGHT))
            && !frame.draws_in(left, top, label - INSET, row + self.px(ROW_HEIGHT))
            && frame.is_background(art + INSET, inside) == Some(true)
            && frame.is_background(art - INSET, inside) == Some(false)
    }

    /// Whether the page of the buttons of a game shows, focus on its layout.
    pub fn shows_buttons(&self, frame: &Frame) -> bool {
        self.shows_button_rows(frame, BG_ELEVATED, BG_RAISED)
    }

    /// Whether the page of the buttons of a game shows, focus on its first
    /// button.
    pub fn shows_first_button_focused(&self, frame: &Frame) -> bool {
        self.shows_button_rows(frame, BG_RAISED, BG_ELEVATED)
    }

    /// Whether the layout, centred, and the first button, at `marginX` and
    /// `space4` under it, have these fills.
    fn shows_button_rows(&self, frame: &Frame, layout: [u8; 3], button: [u8; 3]) -> bool {
        let inside = self.px(RADIUS_MEDIUM);
        let rows = [
            ((self.width - self.px(DIALOG_WIDTH)) / 2.0, CONTENT_TOP),
            (self.px(MARGIN_X), CONTENT_TOP + ROW_HEIGHT + SPACE4),
        ];
        rows.into_iter()
            .zip([layout, button])
            .all(|((left, top), fill)| {
                frame.is(left + inside, self.px(top) + inside, fill) == Some(true)
            })
    }

    /// Whether the list of what a button can do shows: its card over a page
    /// that its scrim dims.
    pub fn shows_button_choice(&self, frame: &Frame) -> bool {
        let middle = self.height / 2.0;
        let card = (self.width - self.px(CHOICE_WIDTH)) / 2.0;
        frame.colour(self.px(MARGIN_X) / 2.0, middle) == Some(under_scrim(BG_BASE))
            && frame.is(card + self.px(SPACE6) / 2.0, middle, BG_ELEVATED) == Some(true)
    }

    /// Whether a dialog shows over a screen: its card, seen in its left
    /// padding, is centred.
    pub fn shows_dialog(&self, frame: &Frame) -> bool {
        let x = self.width / 2.0 - self.px((DIALOG_WIDTH - SPACE6) / 2.0);
        frame.is(x, self.height / 2.0, BG_ELEVATED) == Some(true)
    }

    /// Whether the test core's game shows, its picture centred.
    pub fn shows_the_game(&self, frame: &Frame) -> bool {
        let (x, y) = (self.width / 2.0, self.height / 2.0);
        let away = self.height / 8.0;
        [(-away, -away), (away, -away), (-away, away), (away, away)]
            .into_iter()
            .zip(GAME_QUARTERS)
            .all(|((dx, dy), colour)| frame.is(x + dx, y + dy, colour) == Some(true))
    }

    /// Whether the game's picture reaches the edges of the screen. The test
    /// core draws a strip of bits under its quarters.
    pub fn shows_the_game_stretched(&self, frame: &Frame) -> bool {
        let (right, lower) = (self.width - INSET, self.height * 0.75);
        [
            (INSET, INSET),
            (right, INSET),
            (INSET, lower),
            (right, lower),
        ]
        .into_iter()
        .zip(GAME_QUARTERS)
        .all(|((x, y), colour)| frame.is(x, y, colour) == Some(true))
    }

    /// Whether the companion shows a game: its art at `marginX`, centred,
    /// and its title and details in the same height beside it.
    pub fn shows_companion_game(&self, frame: &Frame) -> bool {
        let (left, middle) = (self.px(MARGIN_X), self.height / 2.0);
        let half = self.px(COMPANION_ART / 2.0);
        let right = left + self.px(COMPANION_ART);
        frame.is_background(left - INSET, middle) == Some(true)
            && frame.is_background(left + INSET, middle) == Some(false)
            && frame.is_background(right - INSET, middle) == Some(false)
            && frame.is_background(right + INSET, middle) == Some(true)
            && frame.is_background((left + right) / 2.0, middle - half - INSET) == Some(true)
            && frame.is_background((left + right) / 2.0, middle - half + INSET) == Some(false)
            && frame.draws_in(
                right + INSET,
                middle - half,
                self.width - self.px(MARGIN_X),
                middle + half,
            )
    }

    /// Whether the companion shows the time and no game's art: text at the
    /// middle of its left, on one flat colour, which the compositor dims
    /// beside a game.
    pub fn shows_companion_clock(&self, frame: &Frame) -> bool {
        let Some(background) = frame.colour(INSET, INSET) else {
            return false;
        };
        let art = self.px(COMPANION_ART / 2.0);
        let (top, bottom) = (self.height / 2.0 - art, self.height / 2.0 + art);
        let left = self.px(MARGIN_X) + INSET;
        let right = self.width - self.px(MARGIN_X);
        !frame.differs_in(left, top - INSET, right, top + INSET, background)
            && !frame.differs_in(left, bottom - INSET, right, bottom + INSET, background)
            && frame.differs_in(
                left,
                self.height / 2.0 - self.px(HEADING_LINE + BURN_IN_SHIFT),
                left + art,
                self.height / 2.0,
                background,
            )
    }

    /// Whether the companion shows what plays: the time, text under it, and
    /// the compositor's dimming over them.
    pub fn shows_companion_playing(&self, frame: &Frame) -> bool {
        let Some(background) = frame.colour(INSET, INSET) else {
            return false;
        };
        let (left, middle) = (self.px(MARGIN_X), self.height / 2.0);
        background != BG_BASE
            && self.shows_companion_clock(frame)
            && frame.differs_in(
                left,
                middle + self.px(HEADING_LINE),
                left + self.px(COMPANION_ART),
                middle + self.px(COMPANION_ART / 2.0) - INSET,
                background,
            )
    }

    /// The companion draws nothing in its margins: no status bar, no hints.
    pub fn check_companion_margins(&self, frame: &Frame) -> Vec<String> {
        let half = self.px(COMPANION_ART / 2.0) + INSET;
        let middle = self.height / 2.0;
        [
            (0.0, 0.0, self.width, middle - half),
            (0.0, middle + half, self.width, self.height),
            (0.0, 0.0, self.px(MARGIN_X) - INSET, self.height),
            (
                self.width - self.px(MARGIN_X) + INSET,
                0.0,
                self.width,
                self.height,
            ),
        ]
        .into_iter()
        .filter(|&(left, top, right, bottom)| frame.draws_in(left, top, right, bottom))
        .map(|(left, top, right, bottom)| {
            format!("the companion draws within ({left:.0}, {top:.0}) to ({right:.0}, {bottom:.0})")
        })
        .collect()
    }

    /// The left edge of the quick access entries.
    fn menu_left(&self) -> f64 {
        self.width - self.px(OVERLAY_PANEL_WIDTH - PANEL_PADDING_X)
    }

    /// The top of each entry of quick access over a game whose title is on
    /// one line: they follow the status bar's line and the game, the groups
    /// `space4` apart.
    fn menu_tops(&self) -> Vec<f64> {
        let game = HEADING_LINE + 2.0 * CAPTION_LINE;
        let first = MARGIN_TOP + STATUS_BAR_HEIGHT + SPACE5 + game + SPACE5;
        MENU_GROUPS
            .iter()
            .enumerate()
            .flat_map(|(group, &entries)| std::iter::repeat_n(group as f64 * SPACE4, entries))
            .enumerate()
            .map(|(entry, gaps)| self.px(first + entry as f64 * ROW_HEIGHT + gaps))
            .collect()
    }

    /// The top of each entry of the options of a game whose title is on one
    /// line, played before: Play or Resume, Game details and Buttons, then
    /// Remove game or Close game, which stands apart.
    fn option_tops(&self) -> Vec<f64> {
        // Lines of text are whole pixels.
        let line = |units| self.px(units).round();
        let header = line(HEADING_LINE) + 2.0 * line(CAPTION_LINE);
        let first = self.px(PANEL_PADDING_Y) + header + self.px(SPACE5);
        let row = self.px(ROW_HEIGHT);
        vec![
            first,
            first + row,
            first + 2.0 * row,
            first + 3.0 * row + self.px(SPACE4),
        ]
    }

    /// The entries of the options of a game.
    pub fn check_option_entries(&self, frame: &Frame, focused: usize) -> Vec<String> {
        let left = self.px(PANEL_PADDING_X);
        let tops = self.option_tops();
        self.check_entries(frame, "the options panel", left, &tops, focused)
    }

    /// The entries of a panel, which start at `left`: each at its top with
    /// its icon, only the entry `focused` filled and framed, and nothing
    /// drawn where one more would be.
    fn check_entries(
        &self,
        frame: &Frame,
        panel: &str,
        left: f64,
        tops: &[f64],
        focused: usize,
    ) -> Vec<String> {
        let icon = left + self.px(ROW_PADDING);
        let inside = self.px(FOCUS_FRAME_WIDTH) + INSET;
        let mut failures = Vec::new();
        for (entry, &top) in tops.iter().enumerate() {
            let bottom = top + self.px(ROW_HEIGHT);
            let fill = if entry == focused {
                BG_ELEVATED
            } else {
                BG_RAISED
            };
            // Between the entry's edge, past its corner, and its icon.
            if frame.is(left + self.px(RADIUS_MEDIUM), (top + bottom) / 2.0, fill) != Some(true) {
                failures.push(format!(
                    "{panel}'s entry {entry} is not as focus on {focused} fills it"
                ));
            }
            let edge = top + self.px(FOCUS_FRAME_WIDTH / 2.0);
            let framed = frame.is(icon, edge, FOCUS_RING) == Some(true);
            if framed != (entry == focused) {
                failures.push(format!(
                    "{panel}'s entry {entry} has {} frame, focus on {focused}",
                    if framed { "a" } else { "no" }
                ));
            }
            if !frame.differs_in(
                icon,
                top + inside,
                icon + self.px(ICON_ROW),
                bottom - inside,
                fill,
            ) {
                failures.push(format!("{panel} has no entry {entry}"));
            }
        }
        let end = tops.last().map_or(0.0, |top| top + self.px(ROW_HEIGHT));
        if frame.differs_in(
            icon,
            end + INSET,
            icon + self.px(ICON_ROW),
            end + self.px(ROW_HEIGHT),
            BG_RAISED,
        ) {
            failures.push(format!("{panel} has one entry too many"));
        }
        failures
    }

    /// Quick access under a dialog, whose scrim dims it evenly: no entry is
    /// filled or framed.
    fn menu_unfocused(&self, frame: &Frame) -> bool {
        let panel = self.panel_colour(frame);
        // At the right end of the entries: a dialog that does not fit beside
        // the panel covers part of it.
        let end = self.width - self.px(PANEL_PADDING_X + RADIUS_MEDIUM);
        self.menu_tops().into_iter().all(|top| {
            let edge = top + self.px(FOCUS_FRAME_WIDTH / 2.0);
            let middle = top + self.px(ROW_HEIGHT / 2.0);
            frame.colour(end, middle) == panel && frame.colour(end, edge) == panel
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of pixels: the ground, the edge of a glyph and its inside.
    fn text(ground: u8, edge: u8, inside: u8) -> Frame {
        let grey = |value| [value, value, value, 0xff];
        Frame {
            width: 3,
            height: 1,
            pixels: [grey(ground), grey(edge), grey(inside)].concat(),
        }
    }

    #[test]
    fn text_drawn_again_is_at_the_same_level() {
        let lit = text(34, 138, 242);
        assert!(text(34, 141, 242).is_at_level(&lit, 1.0));
        assert!(text(10, 42, 73).is_at_level(&lit, 0.3));
    }

    #[test]
    fn a_fade_that_has_not_ended_is_not_at_its_level() {
        let lit = text(34, 138, 242);
        assert!(!text(33, 135, 237).is_at_level(&lit, 1.0));
        assert!(!text(11, 43, 75).is_at_level(&lit, 0.3));
        assert!(!text(0, 1, 2).is_at_level(&lit, 0.0));
    }

    #[test]
    fn a_fill_lost_in_the_dimmed_picture_is_seen() {
        let lit = text(34, 138, 242);
        assert!(!text(5, 41, 73).is_at_level(&lit, 0.3));
    }
}
