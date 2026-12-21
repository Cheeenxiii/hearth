//! The scene the compositor is expected to draw, computed independently of
//! its code: the compositor's image in logical space, then its placement on
//! the physical panel for each panel orientation.

/// The backdrop as captured: `scene::BACKDROP` in 8-bit RGBA.
pub const BACKDROP: [u8; 4] = [16, 19, 24, 255];
/// The ember mark as captured: `scene::EMBER` in 8-bit RGBA.
pub const EMBER: [u8; 4] = [232, 162, 58, 255];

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

/// The ember mark in logical coordinates: a fifth of the width, centred,
/// three quarters down.
pub fn ember(logical: (u32, u32)) -> Rect {
    let (w, h) = logical;
    let ember_w = (w / 5).max(1);
    let ember_h = (h / 60).max(2);
    Rect {
        x: (w - ember_w) / 2,
        y: h * 3 / 4 - ember_h / 2,
        w: ember_w,
        h: ember_h,
    }
}

/// Expected colour of every physical pixel of a panel showing only the
/// compositor's image.
pub fn compositor_image(
    mode: (u32, u32),
    orientation: Orientation,
) -> impl Fn(u32, u32) -> [u8; 4] {
    let ember = orientation.to_panel(ember(orientation.logical_size(mode)), mode);
    move |x, y| {
        if ember.contains(x, y) {
            EMBER
        } else {
            BACKDROP
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deck_ember_lies_along_the_left_edge_of_the_panel() {
        let mode = (800, 1280);
        let orientation = Orientation::RightSideUp;
        let ember = orientation.to_panel(ember(orientation.logical_size(mode)), mode);
        assert_eq!(
            ember,
            Rect {
                x: 193,
                y: 512,
                w: 13,
                h: 256
            }
        );
    }

    #[test]
    fn every_orientation_keeps_the_ember_on_the_panel() {
        for orientation in Orientation::ALL {
            let mode = (800, 1280);
            let ember = orientation.to_panel(ember(orientation.logical_size(mode)), mode);
            assert!(
                ember.x + ember.w <= mode.0 && ember.y + ember.h <= mode.1,
                "{orientation:?}"
            );
        }
    }
}
