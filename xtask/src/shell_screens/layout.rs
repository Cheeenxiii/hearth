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
/// `bgElevated`: a system button, the selected section of Settings, the
/// active tab, and a focused row inside its frame.
const BG_ELEVATED: [u8; 3] = [0x22, 0x24, 0x28];

/// `focusFill`, a focused system button.
pub const FOCUS_FILL: [u8; 3] = [0xf2, 0xf3, 0xf5];

// Sizes in design units, from design-system.md, "Sizes", except where noted.
/// `marginX`.
pub const MARGIN_X: f64 = 64.0;
/// `marginTop`.
const MARGIN_TOP: f64 = 40.0;
/// `marginBottom`.
const MARGIN_BOTTOM: f64 = 36.0;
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
/// The buttons of the system row: Import, then Settings.
const SYSTEM_BUTTONS: usize = 2;
/// `focusGap`, `focusRingWidth`.
const FOCUS_GAP: f64 = 4.0;
const FOCUS_RING_WIDTH: f64 = 5.0;
/// `focusFrameWidth`, the frame of the focused entry of the HOME menu.
const FOCUS_FRAME_WIDTH: f64 = 4.0;
/// `libraryTile`, the least width of a tile of the library, and
/// `libraryGapX`.
const LIBRARY_TILE: f64 = 228.0;
const LIBRARY_GAP_X: f64 = 32.0;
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
/// `space5`: around the game in the header of the HOME menu.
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
/// `overlayPanelWidth`, the panel of the HOME menu and of the options of a
/// game.
const OVERLAY_PANEL_WIDTH: f64 = 640.0;
/// `panelPaddingX`, `panelPaddingY`.
const PANEL_PADDING_X: f64 = 32.0;
const PANEL_PADDING_Y: f64 = 40.0;
/// The lines of caption type under the game's title in the HOME menu.
const CAPTION_LINE: f64 = 32.0;
/// `companionArt`.
const COMPANION_ART: f64 = 420.0;
/// `burnInShift`.
const BURN_IN_SHIFT: f64 = 24.0;
/// `rowHeight`, `rowPadding`, `iconRow`, `radiusMedium`: an entry of the
/// HOME menu, a section or a row of Settings.
const ROW_HEIGHT: f64 = 80.0;
const ROW_PADDING: f64 = 28.0;
const ICON_ROW: f64 = 44.0;
const RADIUS_MEDIUM: f64 = 16.0;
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
/// The sections of Settings: Display, Controllers and System.
pub const SETTINGS_SECTIONS: usize = 3;
/// The rows of Display on a console without a second display: Interface
/// size, Screen off after, Picture, Around the picture and Fill the screen.
pub const DISPLAY_ROWS: usize = 5;
/// What the largest interface size multiplies every size by.
const LARGER: f64 = 1.3;

/// The groups of the HOME menu over a game, on a console that cannot sleep:
/// Resume, Home and Close game, then Volume, then Power.
const MENU_GROUPS: [usize; 3] = [3, 1, 1];
/// The place of Close game among the entries.
pub const CLOSE_GAME: usize = 2;
/// The place of Power, the last entry.
pub const POWER: usize = 4;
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
/// `dialogWidth` and `dialogArt`.
const DIALOG_WIDTH: f64 = 800.0;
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

/// The stand-in controllers, each a player dot at the bottom left.
const CONTROLLERS: usize = 2;

/// Pixels inside an edge where a sample no longer touches its antialiasing.
const INSET: f64 = 3.0;

/// A colour under `scrim`.
fn under_scrim(colour: [u8; 3]) -> [u8; 3] {
    colour.map(|channel| (f64::from(channel) * 0.4).round() as u8)
}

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

    /// Whether the frame is `lit` shown at `level`, from 0 (black) to 1, but
    /// for the clock, which may have moved on.
    pub fn is_at_level(&self, lit: &Self, level: f64) -> bool {
        let pixels = self.pixels.chunks_exact(4).zip(lit.pixels.chunks_exact(4));
        let differing = pixels.filter(|(shown, lit)| {
            (shown.iter().zip(*lit).take(3))
                .any(|(&shown, &lit)| (f64::from(shown) - f64::from(lit) * level).abs() > 2.0)
        });
        self.pixels.len() == lit.pixels.len() && differing.count() * 400 < self.pixels.len()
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

    /// Whether the focus ring is drawn at the left of a tile that starts at
    /// `left`, on a line `y` that crosses it: whether `focusRing` shows
    /// anywhere across the ring's width, wherever its edges round to; `None`
    /// when that is not wholly in the frame.
    fn ringed(&self, frame: &Frame, left: f64, y: f64) -> Option<bool> {
        let mut x = left - self.px(FOCUS_GAP + FOCUS_RING_WIDTH);
        let mut ringed = false;
        while x < left - self.px(FOCUS_GAP) {
            ringed |= frame.is(x, y, FOCUS_RING)?;
            x += 1.0;
        }
        Some(ringed)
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
            let gap = left - self.px(HOME_TILE_GAP) / 2.0;
            if frame.is_background(gap, y) == Some(false) {
                failures.push(format!(
                    "the gap before tile {tile} at x = {gap:.0} is drawn"
                ));
            }
            let ringed = self.ringed(frame, left, y);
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

    /// The top and bottom of the line of the titles over the tiles, whose
    /// bottom is `space3` above the focus ring.
    fn title_line(&self) -> (f64, f64) {
        let ring = self.row_middle() - self.px(HOME_TILE / 2.0 + FOCUS_GAP + FOCUS_RING_WIDTH);
        let bottom = ring - self.px(SPACE3);
        (bottom - self.px(LABEL_LINE), bottom)
    }

    /// The titles over the tiles: one over the focused tile when `titled`,
    /// with nothing right above its line, nor between it and the focus ring,
    /// and none over the others.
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
            if self.ringed(frame, button, middle) != Some(focused) {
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
        if frame.is(shape + INSET, middle, BG_RAISED) != Some(true)
            || frame.is_background(shape - INSET, middle) != Some(true)
        {
            failures.push(format!(
                "the shape of the system row does not start at x = {shape:.0}"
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

    /// The left edge of the Settings sections, and that of the rows.
    fn settings_lefts(&self) -> (f64, f64) {
        let sections = MARGIN_X - ROW_PADDING;
        let rows = sections + SETTINGS_NAV_WIDTH + ROW_PADDING + SPACE5;
        (self.px(sections), self.px(rows))
    }

    /// The top of each row of Display on a console without a second display:
    /// Interface size level with the first section, Screen off after, then the
    /// header of "Game picture" and its rows.
    fn display_tops(&self) -> [f64; DISPLAY_ROWS] {
        let picture = CONTENT_TOP + 2.0 * ROW_HEIGHT + SPACE4 + CAPTION_LINE + SPACE2;
        [
            CONTENT_TOP,
            CONTENT_TOP + ROW_HEIGHT,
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
        let (_, left) = self.settings_lefts();
        let right = self.width - self.px(MARGIN_X);
        let mut failures = Vec::new();
        for (row, top) in self.display_tops().into_iter().enumerate() {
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

    /// The controllers stand at the bottom left: the controller icon, then
    /// one player dot for each stand-in controller, and no more.
    pub fn check_controllers(&self, frame: &Frame) -> Vec<String> {
        let left = self.px(MARGIN_X);
        let bottom = self.height - self.px(MARGIN_BOTTOM);
        let top = bottom - self.px(ICON_SIZE);
        let mut failures = Vec::new();
        if !frame.draws_in(left, top, left + self.px(ICON_SIZE), bottom) {
            failures.push("no controller icon at the bottom left".to_owned());
        }
        let middle = (top + bottom) / 2.0;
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
        if self.ringed(frame, left, middle) != Some(focused) {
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

    /// What a column of a profile leaves on each side of its disc.
    fn profile_ring_room(&self) -> f64 {
        self.px(FOCUS_GAP + FOCUS_RING_WIDTH).ceil()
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
        let ring = self.profile_ring_room();
        let disc = tile - 2.0 * ring;
        let middle = top + disc / 2.0;
        let name = top + disc + self.px(SPACE3);
        let gap = self.profile_gap();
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
            if self.ringed(frame, column + ring, middle) != Some(index == focused) {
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
        let disc = tile - 2.0 * self.profile_ring_room();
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
        let ring = self.profile_ring_room();
        let tile = self.profile_tile(self.width - 2.0 * self.px(MARGIN_X) - 2.0 * padding);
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

    /// Whether a confirm dialog shows in the middle of the screen.
    pub fn shows_dialog(&self, frame: &Frame) -> bool {
        let half = self.px(DIALOG_WIDTH / 2.0);
        let middle = self.height / 2.0;
        [(half - INSET, true), (half + INSET, false)]
            .into_iter()
            .flat_map(|(away, inside)| [(-away, inside), (away, inside)])
            .all(|(away, inside)| {
                frame.is(self.width / 2.0 + away, middle, BG_ELEVATED) == Some(inside)
            })
    }

    /// Text entry: the field alone in the middle of its line, with the
    /// keyboard as wide as the margins allow under it.
    pub fn shows_text_entry(&self, frame: &Frame) -> bool {
        let bottom = self.height - self.px(DESCRIPTION_BOTTOM);
        let top = self.px(CONTENT_TOP);
        let keyboard = self
            .px(KEYBOARD_MAX_HEIGHT)
            .min(bottom - top - self.px(TEXT_FIELD_ZONE));
        let field = (top + bottom - keyboard) / 2.0;
        let half = self.px(TEXT_FIELD_WIDTH / 2.0);
        let middle = self.width / 2.0;
        let key = bottom - keyboard / 10.0;
        frame.is(middle - half + self.px(ROW_PADDING / 2.0), field, BG_RAISED) == Some(true)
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
            if self.ringed(frame, left, middle) != Some(column == 0) {
                failures.push(format!(
                    "the focus ring of picture {column} is not as focus on the first"
                ));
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

    /// The columns of the library.
    pub fn library_columns(&self) -> usize {
        let room = self.width / self.unit - 2.0 * MARGIN_X + LIBRARY_GAP_X;
        (room / (LIBRARY_TILE + LIBRARY_GAP_X)).floor().max(1.0) as usize
    }

    /// The left edge of the last tile of the library's first row, and the
    /// middle of that row.
    fn library_row_end(&self) -> (f64, f64) {
        let gap = self.px(LIBRARY_GAP_X);
        let columns = self.library_columns() as f64;
        let right = self.width - self.px(MARGIN_X);
        let tile = (right - self.px(MARGIN_X) - (columns - 1.0) * gap) / columns;
        let top = self.px(MARGIN_TOP + STATUS_BAR_HEIGHT + SPACE6);
        (right - tile, top + tile / 2.0)
    }

    /// Whether the last tile of the library's first row has the focus ring.
    pub fn library_row_end_ringed(&self, frame: &Frame) -> bool {
        let (left, y) = self.library_row_end();
        self.ringed(frame, left, y) == Some(true)
    }

    /// The library under a layer that dims it evenly: its first tile, focused
    /// before, has no focus ring.
    pub fn check_library_unfocused(&self, frame: &Frame) -> Vec<String> {
        let left = self.px(MARGIN_X);
        let (_, y) = self.library_row_end();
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

    /// The HOME menu's panel above its header, where every screen under it
    /// has its background.
    fn panel_colour(&self, frame: &Frame) -> Option<[u8; 3]> {
        let x = self.width - self.px(OVERLAY_PANEL_WIDTH / 2.0);
        frame.colour(x, self.px(MARGIN_TOP) / 2.0)
    }

    /// Whether the HOME menu shows, with no dialog over it.
    pub fn shows_menu(&self, frame: &Frame) -> bool {
        self.panel_colour(frame) == Some(BG_RAISED)
    }

    /// Whether a dialog shows over the HOME menu: its scrim dims the panel.
    pub fn shows_menu_dialog(&self, frame: &Frame) -> bool {
        self.panel_colour(frame) == Some(under_scrim(BG_RAISED))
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

    /// The left edge of the HOME menu's entries.
    fn menu_left(&self) -> f64 {
        self.width - self.px(OVERLAY_PANEL_WIDTH - PANEL_PADDING_X)
    }

    /// The top of each entry of the HOME menu over a game whose title is on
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

    /// The entries of the HOME menu over a game.
    pub fn check_menu_entries(&self, frame: &Frame, focused: usize) -> Vec<String> {
        let tops = self.menu_tops();
        self.check_entries(frame, "the HOME menu", self.menu_left(), &tops, focused)
    }

    /// The top of each entry of the options of a game whose title is on one
    /// line, played before: Play and Game details, or, `paused`, Resume, Game
    /// details and Close game, which stands apart.
    fn option_tops(&self, paused: bool) -> Vec<f64> {
        // Lines of text are whole pixels.
        let line = |units| self.px(units).round();
        let header = line(HEADING_LINE) + 2.0 * line(CAPTION_LINE);
        let first = self.px(PANEL_PADDING_Y) + header + self.px(SPACE5);
        let row = self.px(ROW_HEIGHT);
        let mut tops = vec![first, first + row];
        tops.extend(paused.then_some(first + 2.0 * row + self.px(SPACE4)));
        tops
    }

    /// The entries of the options of a game, `paused` or not running.
    pub fn check_option_entries(&self, frame: &Frame, paused: bool, focused: usize) -> Vec<String> {
        let left = self.px(PANEL_PADDING_X);
        let tops = self.option_tops(paused);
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

    /// The HOME menu under a dialog, whose scrim dims it evenly: no entry is
    /// filled or framed.
    pub fn check_menu_unfocused(&self, frame: &Frame) -> Vec<String> {
        let panel = self.panel_colour(frame);
        // At the right end of the entries: a dialog that does not fit beside
        // the panel covers part of it.
        let end = self.width - self.px(PANEL_PADDING_X + RADIUS_MEDIUM);
        let mut failures = Vec::new();
        for (entry, top) in self.menu_tops().into_iter().enumerate() {
            let edge = top + self.px(FOCUS_FRAME_WIDTH / 2.0);
            let middle = top + self.px(ROW_HEIGHT / 2.0);
            let fill = frame.colour(end, middle);
            let frame_edge = frame.colour(end, edge);
            if fill != panel || frame_edge != panel {
                failures.push(format!(
                    "the HOME menu's entry {entry} shows focus under a dialog"
                ));
            }
        }
        failures
    }
}
