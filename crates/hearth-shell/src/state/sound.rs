//! What an input sounds like (`docs/design/design-system.md`, "Sound").

use hearth_design::sounds::Sound;
use hearth_design::text_entry::{self, Reply};

use super::add::Add;
use super::clock::Editor;
use super::import::ImportAccept;
use super::installer::Installer;
use super::profiles::ProfilesAccept;
use super::{
    Accepts, Act, CriticalDialog, Effect, FirstBoot, Home, ImportStep, MenuEntry, MenuOver, Mode,
    Outcome, PowerRequest, ProfileRow, ProfilesPlace, RowKind, Screen, SettingsScreen, Shell,
    SortingRow,
};

/// The focus or a value moves with one sound at most in this long while a
/// direction is held.
const MOVE_SOUND_INTERVAL_MS: u64 = 50;
/// The sound of a console that is on plays this long at most after its first
/// screen shows.
const BOOT_SOUND_WAIT_MS: u64 = 2000;

/// What the sound of a press depends on: what is in front, and its focus.
pub(super) struct Scene {
    screen: Screen,
    home: Home,
    settings: SettingsScreen,
    /// How many players took their number in a new order.
    ordered: usize,
    first_boot: Option<FirstBoot>,
    installer: Option<Installer>,
    /// The focused region, and city once one is open.
    zones: Option<(usize, Option<usize>)>,
    editor: Option<Editor>,
    add: Option<Add>,
    import: ImportScene,
    profiles: ProfilesScene,
    who_plays: Option<(usize, usize)>,
    menu_entry: Option<MenuEntry>,
    disc_menu: Option<usize>,
    power_menu: Option<PowerRequest>,
    lost_dialog: bool,
    critical_dialog: Option<CriticalDialog>,
    screen_choice: Option<Mode>,
    typing: bool,
    accepts: Accepts,
}

/// Where the Import screen is.
#[derive(PartialEq)]
struct ImportScene {
    step: Option<ImportStep>,
    drive: Option<usize>,
    game: Option<usize>,
    /// The first line shown of the games not imported.
    line: Option<usize>,
}

/// Where the Profiles screen is.
#[derive(PartialEq)]
struct ProfilesScene {
    place: ProfilesPlace,
    focus: usize,
    row: ProfileRow,
    collection: usize,
    picture: usize,
}

impl Scene {
    fn quick_access(&self) -> bool {
        matches!(self.screen, Screen::QuickAccess { .. })
    }

    /// Whether the page of a game is over home, or "Sort and filter".
    fn panel(&self) -> bool {
        matches!(
            self.screen,
            Screen::Home {
                options: Some(_),
                ..
            }
        ) || self.screen == Screen::HOME && self.home.sorting.is_some()
    }

    fn launching(&self) -> bool {
        matches!(
            self.screen,
            Screen::Launching(_)
                | Screen::QuickAccess {
                    over: MenuOver::Launching(_),
                    ..
                }
        )
    }

    /// Whether a game is in front, or under quick access.
    fn in_game(&self) -> bool {
        matches!(
            self.screen,
            Screen::Playing
                | Screen::QuickAccess {
                    over: MenuOver::Game,
                    ..
                }
        )
    }

    /// Whether quick access or a panel closed since.
    fn closed_a_panel(&self, after: &Self) -> bool {
        self.quick_access() && !after.quick_access()
            || self.panel() && after.screen == Screen::HOME && !after.panel()
    }

    /// Whether another element has the focus, on another screen or not.
    fn moved(&self, before: &Self) -> bool {
        self.screen != before.screen
            || self.home != before.home
            || self.settings != before.settings
            || self.ordered != before.ordered
            || self.first_boot != before.first_boot
            || self.installer != before.installer
            || self.zones != before.zones
            || self.editor != before.editor
            || self.add != before.add
            || self.import != before.import
            || self.profiles != before.profiles
            || self.who_plays != before.who_plays
            || self.menu_entry != before.menu_entry
            || self.disc_menu != before.disc_menu
            || self.power_menu != before.power_menu
            || self.typing != before.typing
            || self.lost_dialog != before.lost_dialog
            || self.critical_dialog != before.critical_dialog
    }
}

impl Shell {
    /// The sound of the input handled last, if it has one. None plays while a
    /// game is in front, nor while the player has turned them off.
    pub fn sound(&self) -> Option<Sound> {
        self.sound
    }

    /// Whether the input handled last pressed the focused element, which acted.
    pub fn element_pressed(&self) -> bool {
        self.element_pressed
    }

    pub(super) fn scene(&self) -> Scene {
        Scene {
            screen: self.screen,
            home: self.home.clone(),
            settings: self.settings_screen.clone(),
            ordered: self.new_order.len(),
            first_boot: self.first_boot.clone(),
            installer: self.installer.clone(),
            zones: self
                .zone_lists
                .as_ref()
                .map(|lists| (lists.region(), lists.city())),
            editor: self.editor,
            add: self.add,
            import: ImportScene {
                step: self.import.step(),
                drive: self.import.focused_drive(),
                game: self.import.focused_game(),
                line: self.import.outcome().map(Outcome::first_line),
            },
            profiles: ProfilesScene {
                place: self.profiles.place(),
                focus: self.profiles.focus(),
                row: self.profile_row(),
                collection: self.profiles.collection(),
                picture: self.profiles.picture(),
            },
            who_plays: self.who_plays(),
            menu_entry: self.menu_entry(),
            disc_menu: self.disc_menu,
            power_menu: self.power_menu(),
            lost_dialog: self.lost_controllers.is_open(),
            critical_dialog: self.critical_dialog,
            screen_choice: self.displays.mode(),
            typing: self.is_typing(),
            accepts: self.accepts(),
        }
    }

    /// The sound that answers a press, from what it did since `before`.
    pub(super) fn answer(
        &mut self,
        action: Act,
        repeat: bool,
        before: &Scene,
        effects: &[Effect],
    ) -> Option<Sound> {
        let after = self.scene();
        if let Some(sound) = Self::layer_answer(before, &after, effects) {
            return Some(sound);
        }
        if after.launching() && !before.launching() {
            return Some(Sound::Launch);
        }
        match action {
            Act::Accept => match before.accepts {
                Accepts::Nothing => after.moved(before).then_some(Sound::Accept),
                Accepts::Game { .. } | Accepts::Profiles(ProfilesAccept::Choose { .. })
                    if self.recovering =>
                {
                    None
                }
                Accepts::Row(row) if row.kind() == RowKind::Toggle => Some(Sound::Toggle),
                Accepts::Import(ImportAccept::Toggle(_))
                | Accepts::Favourite(_)
                | Accepts::Sorting(SortingRow::NeverPlayed) => Some(Sound::Toggle),
                _ => Some(Sound::Accept),
            },
            Act::Back if before.closed_a_panel(&after) => Some(Sound::PanelClose),
            Act::Back => after.moved(before).then_some(Sound::Back),
            Act::Move(_) => {
                let changed = after.moved(before)
                    || after.screen_choice != before.screen_choice
                    || effects.iter().any(|effect| {
                        matches!(
                            effect,
                            Effect::SetVolume(_) | Effect::SetBrightness(_) | Effect::StoreSettings
                        )
                    });
                changed.then(|| self.move_sound(repeat)).flatten()
            }
        }
    }

    /// The sound of HOME or `quick`, from what it did since `before`: it goes
    /// home, or opens or closes quick access.
    pub(super) fn home_answer(&self, before: &Scene, effects: &[Effect]) -> Option<Sound> {
        let after = self.scene();
        Self::layer_answer(before, &after, effects).or_else(|| {
            if before.in_game() && after.screen == Screen::HOME {
                Some(Sound::Home)
            } else if before.closed_a_panel(&after) {
                Some(Sound::PanelClose)
            } else {
                // Over a launch, HOME only closes the layers in front of it.
                let left = if after.launching() {
                    after.power_menu != before.power_menu
                        || after.critical_dialog != before.critical_dialog
                } else {
                    after.moved(before)
                };
                left.then_some(Sound::Back)
            }
        })
    }

    /// The sound of an edge, or of a menu that opens over the place.
    fn layer_answer(before: &Scene, after: &Scene, effects: &[Effect]) -> Option<Sound> {
        if effects
            .iter()
            .any(|effect| matches!(effect, Effect::Boundary(_)))
        {
            return Some(Sound::Boundary);
        }
        (after.quick_access() && !before.quick_access()
            || after.power_menu.is_some() && before.power_menu.is_none())
        .then_some(Sound::PanelOpen)
    }

    /// The first screen shows.
    pub(super) fn wait_for_boot_sound(&mut self) {
        if self.powered_on {
            self.boot_sound_until_ms = Some(self.now_ms + BOOT_SOUND_WAIT_MS);
        }
    }

    /// The sound of the console that is on, once its first screen shows and an
    /// output can play it, unless another came first.
    pub(super) fn boot_sound(&mut self) {
        let Some(until) = self.boot_sound_until_ms else {
            return;
        };
        if self.sound.is_some() || self.now_ms >= until {
            self.boot_sound_until_ms = None;
        } else if self.volume.is_some() {
            self.boot_sound_until_ms = None;
            self.sound = Some(Sound::Boot);
        }
    }

    /// The sound of the button that opens the page of a game and
    /// closes it.
    pub(super) fn options_answer(&self, before: &Scene) -> Option<Sound> {
        match (before.panel(), self.scene().panel()) {
            (false, true) => Some(Sound::PanelOpen),
            (true, false) => Some(Sound::PanelClose),
            _ => None,
        }
    }

    /// The sound that answers an input of text entry. A key makes that of a
    /// move, the quietest: the player presses many.
    pub(super) fn text_answer(input: text_entry::Input, reply: &Reply) -> Option<Sound> {
        match reply {
            Reply::Boundary(_) => Some(Sound::Boundary),
            Reply::Done(_) => Some(Sound::Accept),
            Reply::Cancelled => Some(Sound::Back),
            Reply::Nothing | Reply::Arranged(_) | Reply::SideChanged => {
                input.is_press().then_some(Sound::Move)
            }
        }
    }

    pub(super) fn move_sound(&mut self, repeat: bool) -> Option<Sound> {
        let recent = self
            .move_sound_ms
            .is_some_and(|last| self.now_ms < last + MOVE_SOUND_INTERVAL_MS);
        if repeat && recent {
            return None;
        }
        self.move_sound_ms = Some(self.now_ms);
        Some(Sound::Move)
    }
}
