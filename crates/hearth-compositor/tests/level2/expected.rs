//! The scene the compositor is expected to draw, computed independently of
//! its code: the design system's `bgBase` for the compositor's image, and
//! the placement of a picture on the physical panel for each panel
//! orientation.

/// The compositor's image as captured: `bgBase` (`#101113`) in 8-bit RGBA.
pub const BG_BASE: [u8; 4] = [0x10, 0x11, 0x13, 255];

/// The opaque capture of a pixel painted with `rgb`.
pub fn opaque(rgb: [u8; 3]) -> [u8; 4] {
    [rgb[0], rgb[1], rgb[2], 255]
}

/// The capture of `rgb` under black at `alpha` opacity, which the
/// compositor blends in 8 bits.
pub fn dimmed(rgb: [u8; 3], alpha: f32) -> [u8; 4] {
    let scale = |channel: u8| (f32::from(channel) * (1.0 - alpha)).round() as u8;
    [scale(rgb[0]), scale(rgb[1]), scale(rgb[2]), 255]
}

/// Whether two captured pixels differ by at most `tolerance` per channel.
pub fn near(got: [u8; 4], want: [u8; 4], tolerance: u8) -> bool {
    got.iter()
        .zip(want)
        .all(|(g, w)| g.abs_diff(w) <= tolerance)
}

/// How a panel is mounted, as the kernel reports it on the connector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Normal,
    UpsideDown,
    LeftSideUp,
    RightSideUp,
}

impl Orientation {
    pub const ALL: [Orientation; 4] = [
        Orientation::Normal,
        Orientation::UpsideDown,
        Orientation::LeftSideUp,
        Orientation::RightSideUp,
    ];

    /// Command-line spelling of the compositor.
    pub fn spelling(self) -> &'static str {
        match self {
            Orientation::Normal => "normal",
            Orientation::UpsideDown => "upside-down",
            Orientation::LeftSideUp => "left-side-up",
            Orientation::RightSideUp => "right-side-up",
        }
    }

    /// The size the user sees for a panel whose native mode is `mode`.
    pub fn logical_size(self, mode: (u32, u32)) -> (u32, u32) {
        match self {
            Orientation::Normal | Orientation::UpsideDown => mode,
            Orientation::LeftSideUp | Orientation::RightSideUp => (mode.1, mode.0),
        }
    }

    /// Maps a rectangle the user sees upright onto the panel's native
    /// pixel grid (`mode` is the native size).
    ///
    /// - Upside down: the panel's native top edge is at the bottom.
    /// - Right side up: the panel is turned a quarter counter-clockwise from
    ///   its native position, so its native right edge is at the top and its
    ///   native top edge on the user's left.
    /// - Left side up: a quarter clockwise; the native left edge is at the
    ///   top and the native top edge on the user's right.
    pub fn to_panel(self, rect: Rect, mode: (u32, u32)) -> Rect {
        let (pw, ph) = mode;
        match self {
            Orientation::Normal => rect,
            Orientation::UpsideDown => Rect {
                x: pw - rect.x - rect.w,
                y: ph - rect.y - rect.h,
                w: rect.w,
                h: rect.h,
            },
            Orientation::RightSideUp => Rect {
                x: pw - rect.y - rect.h,
                y: rect.x,
                w: rect.h,
                h: rect.w,
            },
            Orientation::LeftSideUp => Rect {
                x: rect.y,
                y: ph - rect.x - rect.w,
                w: rect.h,
                h: rect.w,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Expected colour of every physical pixel of a panel showing only the
/// compositor's image.
pub fn compositor_image(_x: u32, _y: u32) -> [u8; 4] {
    BG_BASE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deck_panel_turns_a_picture_a_quarter_counter_clockwise() {
        let mode = (800, 1280);
        let orientation = Orientation::RightSideUp;
        let logical = orientation.logical_size(mode);
        assert_eq!(logical, (1280, 800));
        let picture = Rect {
            x: 100,
            y: 0,
            w: 200,
            h: 50,
        };
        assert_eq!(
            orientation.to_panel(picture, mode),
            Rect {
                x: 750,
                y: 100,
                w: 50,
                h: 200
            }
        );
    }

    #[test]
    fn every_orientation_keeps_a_picture_on_the_panel() {
        let mode = (800, 1280);
        for orientation in Orientation::ALL {
            let (w, h) = orientation.logical_size(mode);
            let corner = Rect {
                x: w - 10,
                y: h - 20,
                w: 10,
                h: 20,
            };
            let panel = orientation.to_panel(corner, mode);
            assert!(
                panel.x + panel.w <= mode.0 && panel.y + panel.h <= mode.1,
                "{orientation:?}"
            );
        }
    }
}
