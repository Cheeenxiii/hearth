//! What an input sounds like (`docs/design/design-system.md`, "Sound").

use hearth_design::sounds::Sound;

use super::{
    Accepts, Act, CriticalDialog, Effect, Home, MenuEntry, MenuOver, Mode, PowerRequest, RowKind,
    Screen, SettingsScreen, Shell,
};

/// The focus or a value moves with one sound at most in this long while a
/// direction is held.
const MOVE_SOUND_INTERVAL_MS: u64 = 50;

/// What the sound of a press depends on: what is in front, and its focus.
pub(super) struct Scene {
    screen: Screen,
    home: Home,
    settings: SettingsScreen,
    menu_entry: Option<MenuEntry>,
    power_menu: Option<PowerRequest>,
    critical_dialog: Option<CriticalDialog>,
    screen_choice: Option<Mode>,
    accepts: Accepts,
}

impl Scene {
    fn home_menu(&self) -> bool {
        matches!(self.screen, Screen::HomeMenu { .. })
    }

    fn launching(&self) -> bool {
        matches!(
            self.screen,
            Screen::Launching { .. }
                | Screen::HomeMenu {
                    over: MenuOver::Launching { .. },
                    ..
                }
        )
    }

    /// Whether another element has the focus, on another screen or not.
    fn moved(&self, before: &Self) -> bool {
        self.screen != before.screen
            || self.home != before.home
            || self.settings != before.settings
            || self.menu_entry != before.menu_entry
            || self.power_menu != before.power_menu
            || self.critical_dialog != before.critical_dialog
    }
}

impl Shell {
    /// The sound of the input handled last, if it has one. None plays while a
    /// game is in front, nor while the player has turned them off.
    pub fn sound(&self) -> Option<Sound> {
        self.sound
    }

    pub(super) fn scene(&self) -> Scene {
        Scene {
            screen: self.screen,
            home: self.home.clone(),
            settings: self.settings_screen.clone(),
            menu_entry: self.menu_entry(),
            power_menu: self.power_menu,
            critical_dialog: self.critical_dialog,
            screen_choice: self.displays.mode(),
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
        if effects
            .iter()
            .any(|effect| matches!(effect, Effect::Boundary(_)))
        {
            return Some(Sound::Boundary);
        }
        if after.home_menu() && !before.home_menu()
            || after.power_menu.is_some() && before.power_menu.is_none()
        {
            return Some(Sound::PanelOpen);
        }
        if after.launching() && !before.launching() {
            return Some(Sound::Launch);
        }
        let menu_closed = before.home_menu() && !after.home_menu();
        match action {
            Act::Accept => match before.accepts {
                Accepts::Nothing => None,
                Accepts::Game { .. } if self.recovering => None,
                Accepts::Row(row) if row.kind() == RowKind::Toggle => Some(Sound::Toggle),
                _ => Some(Sound::Accept),
            },
            Act::Back | Act::Home if menu_closed => Some(Sound::PanelClose),
            Act::Back => after.moved(before).then_some(Sound::Back),
            Act::Home => None,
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

    fn move_sound(&mut self, repeat: bool) -> Option<Sound> {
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
