//! Where each toplevel goes and what each output shows, from the roles of
//! `hearth-shell-v1`, the screens of `hearth-game-v1` and the stage.
//!
//! Every output shows, from bottom to top: the compositor's image, the
//! foreground (cross-faded during a transition), on the primary output the
//! keyboard over a program, the dimming layer, then on the primary output
//! overlays and notices. A retained frame (ADR 0017) is
//! the home of its output until a live home replaces it, whether or not the
//! shell is bound. Output 0 is the primary output; the others follow in
//! connection order.

use std::time::Instant;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size};

use crate::retained::ToplevelId;
use crate::stage::{Crossfade, Foreground, Stage};

/// Opacity of the dimming layer over the home of an output that a
/// single-screen game leaves unused.
pub const IDLE_OUTPUT_DIM: f32 = 0.6;

/// What a toplevel is, as far as placement is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Role {
    /// Home screen of an output.
    Home {
        output: usize,
    },
    /// Home screen of an output that is gone: that of the primary output
    /// while it has no other.
    StrayHome,
    /// The on-screen keyboard over the program in front.
    Keyboard,
    Overlay,
    Notice,
    /// Screen 0 or 1 of a game.
    Game {
        instance_id: String,
        screen: u32,
    },
    /// Never shown: a shell toplevel without a role, or an untrusted client.
    Hidden,
}

impl Role {
    /// The output this role is the home of, if it is one.
    pub fn home_output(&self) -> Option<usize> {
        match self {
            Role::Home { output } => Some(*output),
            Role::StrayHome => Some(0),
            Role::Keyboard | Role::Overlay | Role::Notice | Role::Game { .. } | Role::Hidden => {
                None
            }
        }
    }
}

/// A toplevel known to the layout: its role, whether it has a buffer, and
/// its opacity, below 1 while a home fades in.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub role: Role,
    pub mapped: bool,
    pub opacity: f32,
}

/// A retained frame, as far as the layout is concerned: the toplevel whose
/// snapshot it shows, and where that toplevel was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retained {
    pub toplevel: ToplevelId,
    pub output: usize,
    pub rect: Rectangle<i32, Logical>,
}

/// One layer of an output, bottom to top.
#[derive(Debug, Clone, PartialEq)]
pub enum Layer {
    /// Toplevel `window` (an index into the entries) at `rect`, relative to
    /// the output, with `alpha` as opacity.
    Window {
        window: usize,
        rect: Rectangle<i32, Logical>,
        alpha: f32,
    },
    /// The snapshot of `toplevel` at `rect`, relative to the output, with
    /// `alpha` as opacity.
    Retained {
        toplevel: ToplevelId,
        rect: Rectangle<i32, Logical>,
        alpha: f32,
    },
    /// Black over the whole output with `alpha` as opacity.
    Dim { alpha: f32 },
    /// The picture of the pointer of the program in front, which
    /// [`arrange`] leaves out.
    Cursor(Cursor),
}

/// The picture of the pointer: `surface` at `scale`, with its corner at
/// `origin` of the output.
#[derive(Debug, Clone, PartialEq)]
pub struct Cursor {
    pub surface: WlSurface,
    pub origin: Point<i32, Logical>,
    pub scale: f64,
}

/// The rectangle of a toplevel, relative to the output it is placed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub output: usize,
    pub rect: Rectangle<i32, Logical>,
}

/// How a toplevel's picture is drawn in its place: at `scale`, with the
/// corner of its window geometry at `origin`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub origin: Point<i32, Logical>,
    pub scale: f64,
}

/// Fits a picture of `size` in `place`. One of another size, the last frame
/// a client drew before its place changed or a game window that chose its own
/// size, is scaled to the largest size that keeps its shape, and centred.
pub fn fit(size: Size<i32, Logical>, place: Rectangle<i32, Logical>) -> Fit {
    if size == place.size || size.is_empty() {
        return Fit {
            origin: place.loc,
            scale: 1.0,
        };
    }
    let scale = f64::min(
        f64::from(place.size.w) / f64::from(size.w),
        f64::from(place.size.h) / f64::from(size.h),
    );
    centre(size, scale, place)
}

/// The size at which a game that is offered at most `height` lines sees a place of `size`: of
/// the same shape, so that its picture fills the place.
pub fn offered(size: Size<i32, Logical>, height: Option<u32>) -> Size<i32, Logical> {
    let height = height
        .and_then(|height| i32::try_from(height).ok())
        .filter(|&height| height > 0 && height < size.h);
    let Some(height) = height else {
        return size;
    };
    let width = f64::from(size.w) * f64::from(height) / f64::from(size.h);
    // Even, as the widths of displays are.
    let width = 2 * (width / 2.0).round() as i32;
    (width.max(2), height).into()
}

/// Fits a dialog of `size` over its main window, of size `main` in the same
/// `place`: at the scale of that window, so that both read as one picture,
/// or smaller if it would not fit.
pub fn fit_dialog(
    size: Size<i32, Logical>,
    main: Size<i32, Logical>,
    place: Rectangle<i32, Logical>,
) -> Fit {
    let main = fit(main, place);
    let alone = fit(size, place);
    if alone.scale < main.scale {
        alone
    } else {
        centre(size, main.scale, place)
    }
}

/// A picture of `size` at `scale` in the middle of `place`.
fn centre(size: Size<i32, Logical>, scale: f64, place: Rectangle<i32, Logical>) -> Fit {
    let shown: Size<i32, Logical> = size.to_f64().upscale(scale).to_i32_round();
    let margin = place.size - shown;
    Fit {
        origin: place.loc + Point::from((margin.w / 2, margin.h / 2)),
        scale,
    }
}

/// Where a toplevel with `role` goes. A screen-1 toplevel goes on the second
/// output, or beside screen 0 on the primary output when it is alone; a
/// dual-screen game always splits the primary output when alone.
pub fn place(role: &Role, outputs: &[Size<i32, Logical>], dual_screen: bool) -> Option<Placement> {
    let primary = *outputs.first()?;
    let full = |output: usize, size: Size<i32, Logical>| Placement {
        output,
        rect: Rectangle::from_size(size),
    };
    let half = |index: i32| {
        let width = primary.w / 2;
        Placement {
            output: 0,
            rect: Rectangle::new((index * width, 0).into(), (width, primary.h).into()),
        }
    };
    match role {
        Role::Home { output } => outputs.get(*output).map(|&size| full(*output, size)),
        Role::StrayHome | Role::Keyboard | Role::Overlay | Role::Notice => Some(full(0, primary)),
        Role::Game { screen: 0, .. } if dual_screen && outputs.len() == 1 => Some(half(0)),
        Role::Game { screen: 0, .. } => Some(full(0, primary)),
        Role::Game { screen: 1, .. } => match outputs.get(1) {
            Some(&size) => Some(full(1, size)),
            None => Some(half(1)),
        },
        Role::Game { .. } | Role::Hidden => None,
    }
}

/// Whether the game `instance_id` has a screen-1 toplevel.
pub fn is_dual_screen(entries: &[Entry], instance_id: &str) -> bool {
    entries
        .iter()
        .any(|e| matches!(&e.role, Role::Game { instance_id: id, screen: 1 } if id == instance_id))
}

/// The role of the toplevels that are the home of `output`.
pub fn home_role(entries: &[Entry], output: usize) -> Role {
    let own = Role::Home { output };
    if output == 0 && !entries.iter().any(|e| e.mapped && e.role == own) {
        Role::StrayHome
    } else {
        own
    }
}

/// The output whose home the mapped toplevel at `index` is, if any.
pub fn shown_home(entries: &[Entry], index: usize) -> Option<usize> {
    let entry = entries.get(index).filter(|entry| entry.mapped)?;
    let output = entry.role.home_output()?;
    (entry.role == home_role(entries, output)).then_some(output)
}

/// Whether a program is in front: the keyboard is over nothing else.
fn is_program(foreground: &Foreground) -> bool {
    matches!(foreground, Foreground::Game(_))
}

/// The keyboard over the program in front, while it is shown.
pub fn shown_keyboard(
    entries: &[Entry],
    foreground: &Foreground,
    shell_bound: bool,
) -> Option<usize> {
    entries
        .iter()
        .rposition(|e| e.mapped && e.role == Role::Keyboard)
        .filter(|_| shell_bound && is_program(foreground))
}

/// The layers of every output, bottom to top, the compositor's image
/// excluded. Shell toplevels are shown only while `shell_bound`; retained
/// frames always are.
pub fn arrange(
    outputs: &[Size<i32, Logical>],
    entries: &[Entry],
    retained: &[Retained],
    stage: &Stage,
    shell_bound: bool,
    now: Instant,
) -> Vec<Vec<Layer>> {
    let crossfade = stage.crossfade(now);
    (0..outputs.len())
        .map(|output| {
            let shown = |foreground: &Foreground| {
                foreground_layers(output, foreground, outputs, entries, retained, shell_bound)
            };
            let mut layers = match &crossfade {
                Some(fade) => cross_fade(shown(fade.from), shown(stage.foreground()), fade),
                None => shown(stage.foreground()),
            };
            if output == 0 && shell_bound && is_program(stage.foreground()) {
                layers.extend(windows_with(entries, |r| *r == Role::Keyboard, outputs));
            }
            let dim = stage.dim(now);
            if dim > 0.0 {
                layers.push(Layer::Dim { alpha: dim });
            }
            if output == 0 && shell_bound {
                for role in [Role::Overlay, Role::Notice] {
                    layers.extend(windows_with(entries, |r| *r == role, outputs));
                }
            }
            layers
        })
        .collect()
}

/// The toplevel that takes the touches at a position of `output`. While an
/// overlay is mapped it is the topmost one, on the primary output, and
/// nothing on the others, which are under it too. Otherwise it is the
/// keyboard over the program where it covers the position, else the topmost
/// toplevel of `foreground` that covers the position, as `covers`
/// tells from its place. Notices take none.
pub fn touch_target(
    output: usize,
    outputs: &[Size<i32, Logical>],
    entries: &[Entry],
    foreground: &Foreground,
    shell_bound: bool,
    covers: impl Fn(usize, Rectangle<i32, Logical>) -> bool,
) -> Option<usize> {
    let overlay = entries
        .iter()
        .rposition(|e| shell_bound && e.mapped && e.role == Role::Overlay);
    if overlay.is_some() {
        return overlay.filter(|_| output == 0);
    }
    let keyboard = shown_keyboard(entries, foreground, shell_bound)
        .filter(|&window| output == 0 && covers(window, Rectangle::from_size(outputs[0])));
    if keyboard.is_some() {
        return keyboard;
    }
    foreground_layers(output, foreground, outputs, entries, &[], shell_bound)
        .into_iter()
        .rev()
        .find_map(|layer| match layer {
            Layer::Window { window, rect, .. } => covers(window, rect).then_some(window),
            Layer::Retained { .. } | Layer::Dim { .. } | Layer::Cursor(_) => None,
        })
}

/// The layers of an output during `fade`, from those it showed to those it
/// will show. Home is on top whether it comes or goes: it hides all under it,
/// so the game it uncovers, whose windows and black are several layers, is
/// opaque and looks as it does alone. An output without a home shows the new
/// layers over the old ones.
fn cross_fade(from: Vec<Layer>, to: Vec<Layer>, fade: &Crossfade<'_>) -> Vec<Layer> {
    let (below, above, opacity) = if *fade.from == Foreground::Home && !from.is_empty() {
        (to, from, 1.0 - fade.progress)
    } else {
        (from, to, fade.progress)
    };
    let above = above.into_iter().map(|layer| layer.faded(opacity));
    below.into_iter().chain(above).collect()
}

/// What `foreground` shows on `output`.
fn foreground_layers(
    output: usize,
    foreground: &Foreground,
    outputs: &[Size<i32, Logical>],
    entries: &[Entry],
    retained: &[Retained],
    shell_bound: bool,
) -> Vec<Layer> {
    let home = |output: usize| {
        let mut layers: Vec<Layer> = retained_on(retained, output).collect();
        if shell_bound {
            let role = home_role(entries, output);
            layers.extend(windows_with(entries, |r| *r == role, outputs));
        }
        layers
    };
    match foreground {
        Foreground::Home => home(output),
        Foreground::Game(instance_id) => {
            let dual = is_dual_screen(entries, instance_id);
            let game = windows_with(
                entries,
                |r| matches!(r, Role::Game { instance_id: id, .. } if id == instance_id),
                outputs,
            );
            let on_output: Vec<Layer> = game
                .into_iter()
                .filter(|layer| match layer {
                    Layer::Window { window, .. } => entries
                        .get(*window)
                        .and_then(|e| place(&e.role, outputs, dual))
                        .is_some_and(|p| p.output == output),
                    Layer::Retained { .. } | Layer::Dim { .. } | Layer::Cursor(_) => false,
                })
                .collect();
            if output == 0 || !on_output.is_empty() {
                on_output
            } else {
                let mut layers = home(output);
                layers.push(Layer::Dim {
                    alpha: IDLE_OUTPUT_DIM,
                });
                layers
            }
        }
    }
}

/// The retained frame of `output`, if it holds one.
fn retained_on(retained: &[Retained], output: usize) -> impl Iterator<Item = Layer> + '_ {
    retained
        .iter()
        .filter(move |r| r.output == output)
        .map(|r| Layer::Retained {
            toplevel: r.toplevel,
            rect: r.rect,
            alpha: 1.0,
        })
}

/// Mapped toplevels whose role satisfies `matches`, in mapping order.
fn windows_with(
    entries: &[Entry],
    matches: impl Fn(&Role) -> bool,
    outputs: &[Size<i32, Logical>],
) -> Vec<Layer> {
    entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.mapped && matches(&e.role))
        .filter_map(|(window, e)| {
            let dual = match &e.role {
                Role::Game { instance_id, .. } => is_dual_screen(entries, instance_id),
                _ => false,
            };
            place(&e.role, outputs, dual).map(|p| Layer::Window {
                window,
                rect: p.rect,
                alpha: e.opacity,
            })
        })
        .collect()
}

impl Layer {
    fn faded(self, factor: f32) -> Layer {
        match self {
            Layer::Window {
                window,
                rect,
                alpha,
            } => Layer::Window {
                window,
                rect,
                alpha: alpha * factor,
            },
            Layer::Retained {
                toplevel,
                rect,
                alpha,
            } => Layer::Retained {
                toplevel,
                rect,
                alpha: alpha * factor,
            },
            Layer::Dim { alpha } => Layer::Dim {
                alpha: alpha * factor,
            },
            Layer::Cursor(cursor) => Layer::Cursor(cursor),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::{TRANSITION, eased_progress};

    fn size(w: i32, h: i32) -> Size<i32, Logical> {
        Size::from((w, h))
    }

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn a_smaller_display_has_the_shape_of_the_real_one() {
        for (real, height, shown) in [
            (size(3840, 2160), 1080, size(1920, 1080)),
            (size(3440, 1440), 1080, size(2580, 1080)),
            (size(1366, 768), 720, size(1280, 720)),
            (size(1280, 800), 800, size(1280, 800)),
            (size(1280, 800), 1080, size(1280, 800)),
        ] {
            assert_eq!(offered(real, Some(height)), shown);
        }
        assert_eq!(offered(size(3840, 2160), None), size(3840, 2160));
    }

    #[test]
    fn a_stray_home_is_the_home_of_the_primary_output_only_without_its_own() {
        let stray = entry(Role::StrayHome);
        let own = entry(Role::Home { output: 0 });
        let other = entry(Role::Home { output: 1 });
        let entries = [stray.clone(), other.clone()];
        assert_eq!(shown_home(&entries, 0), Some(0));
        assert_eq!(shown_home(&entries, 1), Some(1));
        let entries = [stray, own.clone(), other];
        assert_eq!(shown_home(&entries, 0), None);
        assert_eq!(shown_home(&entries, 1), Some(0));
        let unmapped = Entry {
            mapped: false,
            ..own
        };
        assert_eq!(shown_home(&[unmapped], 0), None);
        assert_eq!(shown_home(&[entry(Role::Overlay)], 0), None);
    }

    fn entry(role: Role) -> Entry {
        Entry {
            role,
            mapped: true,
            opacity: 1.0,
        }
    }

    fn game(screen: u32) -> Role {
        Role::Game {
            instance_id: "g".into(),
            screen,
        }
    }

    fn window(window: usize, rect: Rectangle<i32, Logical>) -> Layer {
        Layer::Window {
            window,
            rect,
            alpha: 1.0,
        }
    }

    #[test]
    fn a_picture_of_the_size_of_its_place_is_not_scaled() {
        let place = rect(640, 0, 640, 800);
        for content in [size(640, 800), size(0, 0)] {
            assert_eq!(
                fit(content, place),
                Fit {
                    origin: (640, 0).into(),
                    scale: 1.0
                }
            );
        }
    }

    #[test]
    fn a_picture_of_another_size_fits_centred_with_its_shape_kept() {
        assert_eq!(
            fit(size(1280, 800), rect(0, 0, 1920, 1080)),
            Fit {
                origin: (96, 0).into(),
                scale: 1.35
            }
        );
        assert_eq!(
            fit(size(1920, 1080), rect(0, 0, 1280, 800)),
            Fit {
                origin: (0, 40).into(),
                scale: 1280.0 / 1920.0
            }
        );
        assert_eq!(
            fit(size(1920, 1080), rect(960, 0, 960, 1080)),
            Fit {
                origin: (960, 270).into(),
                scale: 0.5
            }
        );
    }

    #[test]
    fn a_dialog_is_centred_at_the_scale_of_its_main_window() {
        let place = rect(0, 0, 1920, 1080);
        assert_eq!(
            fit_dialog(size(200, 100), size(960, 540), place),
            Fit {
                origin: (760, 440).into(),
                scale: 2.0
            }
        );
        assert_eq!(
            fit_dialog(size(200, 100), size(1920, 1080), place),
            Fit {
                origin: (860, 490).into(),
                scale: 1.0
            }
        );
    }

    #[test]
    fn a_dialog_too_large_for_its_place_is_reduced_to_fit() {
        let place = rect(0, 0, 1920, 1080);
        assert_eq!(
            fit_dialog(size(1920, 1080), size(960, 540), place),
            Fit {
                origin: (0, 0).into(),
                scale: 1.0
            }
        );
    }

    #[test]
    fn screens_go_to_their_outputs_or_side_by_side() {
        let two = [size(1280, 800), size(1920, 1080)];
        let one = [size(1280, 800)];
        assert_eq!(
            place(&game(1), &two, true),
            Some(Placement {
                output: 1,
                rect: rect(0, 0, 1920, 1080)
            })
        );
        assert_eq!(
            place(&game(0), &two, true).map(|p| p.rect),
            Some(rect(0, 0, 1280, 800))
        );
        assert_eq!(
            place(&game(0), &one, true).map(|p| p.rect),
            Some(rect(0, 0, 640, 800))
        );
        assert_eq!(
            place(&game(1), &one, true).map(|p| p.rect),
            Some(rect(640, 0, 640, 800))
        );
        assert_eq!(
            place(&game(0), &one, false).map(|p| p.rect),
            Some(rect(0, 0, 1280, 800))
        );
        assert_eq!(
            place(&Role::Overlay, &two, false).map(|p| p.output),
            Some(0)
        );
        assert_eq!(place(&Role::Home { output: 2 }, &two, false), None);
        assert_eq!(place(&Role::Hidden, &two, false), None);
        assert_eq!(place(&Role::Overlay, &[], false), None);
    }

    #[test]
    fn touches_go_to_what_is_shown_under_them() {
        let two = [size(1280, 800), size(1920, 1080)];
        let one = [size(1280, 800)];
        let home = Foreground::Home;
        let playing = Foreground::Game("g".into());
        let mut entries = vec![
            entry(Role::Home { output: 0 }),
            entry(Role::Home { output: 1 }),
            entry(game(0)),
            entry(Role::Notice),
            entry(Role::Hidden),
        ];
        let left = Point::from((100.0, 100.0));
        let right = Point::from((1000.0, 100.0));
        let target = |output, position, outputs: &[_], entries: &[_], foreground, bound| {
            touch_target(output, outputs, entries, foreground, bound, |_, place| {
                place.to_f64().contains(position)
            })
        };
        assert_eq!(target(0, left, &two, &entries, &home, true), Some(0));
        assert_eq!(target(1, left, &two, &entries, &home, true), Some(1));
        assert_eq!(target(0, left, &two, &entries, &playing, true), Some(2));
        assert_eq!(target(1, left, &two, &entries, &playing, true), Some(1));
        assert_eq!(target(0, left, &two, &entries, &home, false), None);

        entries.push(entry(game(1)));
        assert_eq!(target(1, left, &two, &entries, &playing, true), Some(5));
        assert_eq!(target(0, left, &one, &entries, &playing, true), Some(2));
        assert_eq!(target(0, right, &one, &entries, &playing, true), Some(5));

        let dialog = [entry(game(0)), entry(game(0))];
        let beside = |position| {
            touch_target(0, &one, &dialog, &playing, true, |index, place| {
                let covered = if index == 1 {
                    rect(900, 0, 200, 200)
                } else {
                    place
                };
                covered.to_f64().contains(position)
            })
        };
        assert_eq!((beside(left), beside(right)), (Some(0), Some(1)));

        entries.insert(0, entry(Role::Overlay));
        assert_eq!(target(0, left, &two, &entries, &playing, true), Some(0));
        assert_eq!(target(1, left, &two, &entries, &playing, true), None);
        assert_eq!(target(0, left, &two, &entries, &playing, false), Some(3));
    }

    #[test]
    fn the_keyboard_is_between_a_program_and_the_dimming() {
        let now = Instant::now();
        let mut stage = Stage::new(now);
        stage.set_dim(0.3, now);
        let later = now + crate::stage::DIM_FADE;
        let one = [size(1280, 800)];
        let place = rect(0, 0, 1280, 800);
        let entries = [
            entry(Role::Keyboard),
            entry(Role::Home { output: 0 }),
            entry(game(0)),
        ];
        let layers = arrange(&one, &entries, &[], &stage, true, later);
        assert_eq!(layers[0], [window(1, place), Layer::Dim { alpha: 0.3 }]);

        stage.show_game("g", true, true, now);
        stage.finish();
        let layers = arrange(&one, &entries, &[], &stage, true, later);
        assert_eq!(
            layers[0],
            [
                window(2, place),
                window(0, place),
                Layer::Dim { alpha: 0.3 }
            ]
        );
        let layers = arrange(&one, &entries, &[], &stage, false, later);
        assert_eq!(layers[0], [window(2, place), Layer::Dim { alpha: 0.3 }]);
    }

    #[test]
    fn an_overlay_on_the_primary_dims_every_output() {
        let now = Instant::now();
        let mut stage = Stage::new(now);
        stage.set_dim(0.3, now);
        let outputs = [size(1280, 800), size(1920, 1080)];
        let entries = [
            entry(Role::Home { output: 0 }),
            entry(Role::Home { output: 1 }),
            entry(Role::Overlay),
            entry(Role::Hidden),
        ];
        let later = now + crate::stage::DIM_FADE;
        let layers = arrange(&outputs, &entries, &[], &stage, true, later);
        assert_eq!(
            layers[0],
            vec![
                window(0, rect(0, 0, 1280, 800)),
                Layer::Dim { alpha: 0.3 },
                window(2, rect(0, 0, 1280, 800)),
            ]
        );
        assert_eq!(
            layers[1],
            vec![window(1, rect(0, 0, 1920, 1080)), Layer::Dim { alpha: 0.3 },]
        );
    }

    #[test]
    fn without_the_shell_only_games_are_shown() {
        let now = Instant::now();
        let stage = Stage::new(now);
        let entries = [entry(Role::Home { output: 0 }), entry(Role::Notice)];
        let layers = arrange(&[size(800, 600)], &entries, &[], &stage, false, now);
        assert_eq!(layers, vec![Vec::new()]);
    }

    #[test]
    fn a_single_screen_game_dims_the_other_output() {
        let now = Instant::now();
        let mut stage = Stage::new(now);
        stage.show_game("g", true, true, now);
        let entries = [
            entry(Role::Home { output: 0 }),
            entry(Role::Home { output: 1 }),
            entry(game(0)),
        ];
        let outputs = [size(1280, 800), size(1920, 1080)];
        stage.finish();
        let layers = arrange(&outputs, &entries, &[], &stage, true, now + TRANSITION);
        assert_eq!(layers[0], vec![window(2, rect(0, 0, 1280, 800))]);
        assert_eq!(
            layers[1],
            vec![
                window(1, rect(0, 0, 1920, 1080)),
                Layer::Dim {
                    alpha: IDLE_OUTPUT_DIM
                }
            ]
        );
    }

    #[test]
    fn a_dual_screen_game_takes_both_outputs() {
        let now = Instant::now();
        let mut stage = Stage::new(now);
        stage.show_game("g", true, true, now);
        let entries = [
            entry(Role::Home { output: 1 }),
            entry(game(0)),
            entry(game(1)),
        ];
        let outputs = [size(1280, 800), size(1920, 1080)];
        stage.finish();
        let layers = arrange(&outputs, &entries, &[], &stage, true, now + TRANSITION);
        assert_eq!(layers[0], vec![window(1, rect(0, 0, 1280, 800))]);
        assert_eq!(layers[1], vec![window(2, rect(0, 0, 1920, 1080))]);
    }

    /// The windows of the primary output, bottom to top, with their opacity.
    fn windows(entries: &[Entry], stage: &Stage, now: Instant) -> Vec<(usize, f32)> {
        arrange(&[size(1280, 800)], entries, &[], stage, true, now)[0]
            .iter()
            .map(|layer| match layer {
                Layer::Window { window, alpha, .. } => (*window, *alpha),
                other => panic!("unexpected layer {other:?}"),
            })
            .collect()
    }

    #[test]
    fn home_fades_over_the_opaque_game_both_ways() {
        let now = Instant::now();
        let quarter = eased_progress(now, now + TRANSITION / 4, TRANSITION);
        let mut stage = Stage::new(now);
        let entries = [entry(Role::Home { output: 0 }), entry(game(0))];
        stage.show_game("g", true, true, now);
        assert_eq!(
            windows(&entries, &stage, now + TRANSITION / 4),
            [(1, 1.0), (0, 1.0 - quarter)]
        );

        stage.finish();
        stage.show_home(now);
        assert_eq!(
            windows(&entries, &stage, now + TRANSITION / 4),
            [(1, 1.0), (0, quarter)]
        );
    }

    #[test]
    fn a_game_fades_in_where_there_is_no_home() {
        let now = Instant::now();
        let quarter = eased_progress(now, now + TRANSITION / 4, TRANSITION);
        let mut stage = Stage::new(now);
        stage.show_game("g", true, true, now);
        assert_eq!(
            windows(&[entry(game(0))], &stage, now + TRANSITION / 4),
            [(0, quarter)]
        );
    }

    fn retained(output: usize, rect: Rectangle<i32, Logical>) -> Retained {
        Retained {
            toplevel: ToplevelId::default(),
            output,
            rect,
        }
    }

    fn retained_layer(frame: &Retained) -> Layer {
        Layer::Retained {
            toplevel: frame.toplevel,
            rect: frame.rect,
            alpha: 1.0,
        }
    }

    #[test]
    fn a_retained_frame_is_the_home_of_its_output_without_the_shell() {
        let now = Instant::now();
        let stage = Stage::new(now);
        let outputs = [size(1280, 800), size(1920, 1080)];
        let second = retained(1, rect(0, 0, 1920, 1080));
        let layers = arrange(
            &outputs,
            &[],
            std::slice::from_ref(&second),
            &stage,
            false,
            now,
        );
        assert_eq!(layers[0], Vec::new());
        assert_eq!(layers[1], vec![retained_layer(&second)]);
    }

    #[test]
    fn a_retained_frame_lies_under_the_live_home() {
        let now = Instant::now();
        let stage = Stage::new(now);
        let full = rect(0, 0, 800, 600);
        let home = retained(0, full);
        let entries = [entry(Role::Home { output: 0 })];
        let layers = arrange(
            &[size(800, 600)],
            &entries,
            std::slice::from_ref(&home),
            &stage,
            true,
            now,
        );
        assert_eq!(layers, vec![vec![retained_layer(&home), window(0, full)]]);
    }

    #[test]
    fn a_home_that_fades_in_shows_what_was_there_through_it() {
        let now = Instant::now();
        let stage = Stage::new(now);
        let full = rect(0, 0, 800, 600);
        let frame = retained(0, full);
        let entries = [Entry {
            opacity: 0.5,
            ..entry(Role::Home { output: 0 })
        }];
        let layers = arrange(
            &[size(800, 600)],
            &entries,
            std::slice::from_ref(&frame),
            &stage,
            true,
            now,
        );
        let home = Layer::Window {
            window: 0,
            rect: full,
            alpha: 0.5,
        };
        assert_eq!(layers, vec![vec![retained_layer(&frame), home]]);
    }

    #[test]
    fn a_retained_frame_shows_dimmed_on_the_output_a_game_leaves_unused() {
        let now = Instant::now();
        let mut stage = Stage::new(now);
        stage.show_game("g", true, true, now);
        stage.finish();
        let second = retained(1, rect(0, 0, 1920, 1080));
        let entries = [entry(game(0))];
        let outputs = [size(1280, 800), size(1920, 1080)];
        let layers = arrange(
            &outputs,
            &entries,
            std::slice::from_ref(&second),
            &stage,
            false,
            now + TRANSITION,
        );
        assert_eq!(
            layers[1],
            vec![
                retained_layer(&second),
                Layer::Dim {
                    alpha: IDLE_OUTPUT_DIM
                }
            ]
        );
    }

    #[test]
    fn unmapped_toplevels_are_not_shown() {
        let now = Instant::now();
        let stage = Stage::new(now);
        let entries = [Entry {
            role: Role::Home { output: 0 },
            mapped: false,
            opacity: 1.0,
        }];
        let layers = arrange(&[size(800, 600)], &entries, &[], &stage, true, now);
        assert_eq!(layers, vec![Vec::new()]);
    }
}
