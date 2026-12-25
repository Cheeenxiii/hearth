//! A finger on home (`docs/design/interaction.md`, "Touch"). The view tells
//! which element was tapped; it takes the focus, then does what A does on it.

use super::{
    Accepts, Act, Confirm, DialogButton, Effect, HomeView, MenuOver, PowerRequest, ProfilesAccept,
    Screen, Shell,
};

/// A list of elements that a finger can tap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum List {
    CriticalButtons,
    PowerRows,
    /// Those of the dialog that closes the open game to start another.
    DialogButtons,
    WhoPlays,
    RecentRow,
    /// The round buttons of home, the profile's first.
    HomeButtons,
    LibraryTabs,
    /// The tiles of the open tab.
    Library,
}

/// An element by its place in its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Element {
    pub list: List,
    pub index: usize,
}

/// What a finger did. `finger` tells one from another while both are down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Touch {
    /// The first one down landed, on an element or not.
    Landed {
        finger: i32,
    },
    /// It moved further than a tap does. The view can still report a tap:
    /// before Qt 6.10, a `TapHandler` misses the moves of a finger that
    /// scrolls what it is in.
    Moved {
        finger: i32,
    },
    Tapped {
        finger: i32,
        element: Element,
    },
    /// It tapped the hint of B.
    Back {
        finger: i32,
    },
    /// It tapped the no-controller layer.
    Dismissed {
        finger: i32,
    },
    /// It scrolls the row or the grid, or that one stopped.
    Scrolled {
        list: List,
        shows_focus: bool,
    },
}

#[derive(Debug, Clone, Default)]
pub(super) struct Touched {
    /// Whether the primary output has a touch screen.
    pub(super) screen: bool,
    /// The finger that acts: the first one down, unless it woke the console,
    /// until a press or a change of what is in front.
    finger: Option<i32>,
    /// Whether it moved too far to tap, even if it came back.
    moved: bool,
    /// A choice that closes a game: tapped once, it acts at the next tap.
    armed: Option<Accepts>,
    /// The list whose focus a finger scrolled out of view.
    focus_hidden: Option<List>,
    /// Whether the no-controller state shows where a finger would do: it
    /// tapped what needs a controller, or the last one is gone.
    pub(super) misses_controller: bool,
}

impl Touched {
    /// Something else than a finger acts, or what it was on is gone.
    pub(super) fn interrupt(&mut self) {
        self.finger = None;
        self.armed = None;
        self.focus_hidden = None;
    }
}

impl Shell {
    /// Whether a finger scrolled the focus out of view, until a press.
    pub fn focus_hidden(&self) -> bool {
        self.touch.focus_hidden == Some(self.scrolled_list())
    }

    /// Whether the last finger down may act, and scroll.
    pub fn touch_acts(&self) -> bool {
        self.touch.finger.is_some()
    }

    fn scrolled_list(&self) -> List {
        match self.home.view {
            HomeView::Recent => List::RecentRow,
            HomeView::Library => List::Library,
        }
    }

    /// Whether a finger can do without a controller: on home, but for the
    /// options of a game and "Sort and filter", and during a launch.
    pub(super) fn touch_is_enough(&self) -> bool {
        self.touch.screen
            && self.home.sorting.is_none()
            && matches!(
                self.screen,
                Screen::Home { options: None, .. } | Screen::Launching(_)
            )
    }

    /// Whether a tap closes the no-controller layer, with the layers under it
    /// that no finger uses.
    pub fn touch_dismisses(&self) -> bool {
        self.touch.screen
            && !self.critical_dialog_in_front()
            && matches!(
                self.screen,
                Screen::Home { .. }
                    | Screen::Launching(_)
                    | Screen::QuickAccess {
                        over: MenuOver::Home { .. } | MenuOver::Launching(_),
                        ..
                    }
            )
    }

    pub(super) fn touch_screen_changed(&mut self, present: bool) {
        self.touch = Touched {
            screen: present,
            ..Touched::default()
        };
    }

    pub(super) fn touched(&mut self, touch: Touch) -> Vec<Effect> {
        match touch {
            Touch::Landed { finger } => {
                // Text entry has its own fingers.
                if !self.is_typing() {
                    let woke = self.swallowed() || self.idle.activity(self.now_ms);
                    self.touch.finger = (!woke).then_some(finger);
                    self.touch.moved = false;
                    if woke {
                        self.touch.armed = None;
                    }
                }
                Vec::new()
            }
            Touch::Moved { finger } => {
                if self.touch.finger == Some(finger) {
                    self.touch.moved = true;
                }
                Vec::new()
            }
            Touch::Scrolled { list, shows_focus } => {
                if self.touch_acts() && list == self.scrolled_list() {
                    self.touch.focus_hidden = (!shows_focus).then_some(list);
                }
                Vec::new()
            }
            Touch::Tapped { finger, .. } | Touch::Back { finger } | Touch::Dismissed { finger }
                if self.touch.moved || self.touch.finger != Some(finger) =>
            {
                Vec::new()
            }
            Touch::Tapped { element, .. } => self.tapped(element),
            Touch::Dismissed { .. } => self.dismiss_no_controller(),
            Touch::Back { .. }
                if !self.no_controller_in_front() && self.answers_back_by_touch() =>
            {
                self.touch.armed = None;
                self.act(Act::Back, false)
            }
            Touch::Back { .. } => Vec::new(),
        }
    }

    fn tapped(&mut self, element: Element) -> Vec<Effect> {
        let armed = self.touch.armed.take();
        if self.no_controller_in_front() || !self.focus_on(element) || self.accept_comes_too_soon()
        {
            return Vec::new();
        }
        self.touch.focus_hidden = None;
        if element.list == List::LibraryTabs {
            self.stop_repeat();
            self.sound = self.move_sound(false);
            return Vec::new();
        }
        let accepts = self.accepts();
        if self.no_controller.is_driven() {
            if self.closes_a_game(accepts) && armed != Some(accepts) {
                self.touch.armed = Some(accepts);
                self.sound = self.move_sound(false);
                return Vec::new();
            }
        } else if self.touch_is_enough() && needs_controller(accepts) {
            self.touch.misses_controller = true;
            return Vec::new();
        }
        self.act(Act::Accept, false)
    }

    /// The critical battery dialog shows over the no-controller layer.
    fn no_controller_in_front(&self) -> bool {
        self.no_controller.is_open() && !self.critical_dialog_in_front()
    }

    /// Whether A ends the open game, and what it has not saved.
    fn closes_a_game(&self, accepts: Accepts) -> bool {
        self.session.is_some()
            && match accepts {
                Accepts::Button(dialog) => dialog.focus == DialogButton::Confirm,
                Accepts::Power(request) | Accepts::CriticalPower(request) => {
                    request != PowerRequest::Sleep
                }
                _ => false,
            }
    }

    /// Whether the layer in front goes back at a tap on the hint of B.
    fn answers_back_by_touch(&self) -> bool {
        if self.screen.shows_the_game() {
            return false;
        }
        self.system_layer_open()
            || match self.screen {
                Screen::Home {
                    dialog: Some(dialog),
                    ..
                } => matches!(dialog.confirm, Confirm::Switch { .. }),
                Screen::Home { options, .. } => {
                    self.who_plays.is_some()
                        || options.is_none()
                            && self.home.sorting.is_none()
                            && self.home.view == HomeView::Library
                }
                Screen::Launching(_) => true,
                _ => false,
            }
    }

    fn dismiss_no_controller(&mut self) -> Vec<Effect> {
        if !self.no_controller_in_front() || !self.touch_dismisses() {
            return Vec::new();
        }
        self.touch.misses_controller = false;
        self.home.sorting = None;
        if let Screen::QuickAccess { over, .. } = self.screen {
            self.close_menu(over);
        }
        if let Screen::Home {
            options: Some(_),
            dialog,
        } = self.screen
        {
            self.screen = Screen::Home {
                options: None,
                dialog: dialog.filter(|dialog| matches!(dialog.confirm, Confirm::Switch { .. })),
            };
        }
        Vec::new()
    }

    /// Gives the focus to an element of the layer in front; false for one that
    /// is not there, or no longer. Over a game, no layer answers a finger.
    fn focus_on(&mut self, Element { list, index }: Element) -> bool {
        if self.screen.shows_the_game() {
            return false;
        }
        if self.critical_dialog_in_front()
            && let Some(dialog) = &mut self.critical_dialog
        {
            let button = dialog.buttons().nth(index);
            return list == List::CriticalButtons && put(button, &mut dialog.focus);
        }
        if self.power_menu.is_some() {
            let row = self.power_rows().get(index).copied();
            return list == List::PowerRows
                && self
                    .power_menu
                    .as_mut()
                    .is_some_and(|menu| put(row, &mut menu.focus));
        }
        let Screen::Home { options, dialog } = &mut self.screen else {
            return false;
        };
        if let Some(dialog) = dialog {
            let button = dialog.confirm.buttons().get(index).copied();
            return list == List::DialogButtons
                && matches!(dialog.confirm, Confirm::Switch { .. })
                && put(button, &mut dialog.focus);
        }
        if self.who_plays.is_some() {
            return list == List::WhoPlays && self.focus_who_plays(index);
        }
        options.is_none()
            && self.home.sorting.is_none()
            && match (list, self.home.view) {
                (List::RecentRow, HomeView::Recent) if index < self.recent().elements() => {
                    self.home.show_recent(index);
                    true
                }
                (List::HomeButtons, HomeView::Recent) => self.home.focus_button_at(index),
                (List::LibraryTabs, HomeView::Library) => {
                    let tabs = self.library_tabs();
                    let other = tabs.get(index).filter(|&&tab| tab != self.home.library_tab);
                    other.inspect(|&&tab| self.home.show_tab(tab)).is_some()
                }
                (List::Library, HomeView::Library) if index < self.in_tab().len() => {
                    self.home.library_focus = index;
                    true
                }
                _ => false,
            }
    }
}

/// Whether what A does is played, or used, with a controller.
fn needs_controller(accepts: Accepts) -> bool {
    match accepts {
        Accepts::Game { .. }
        | Accepts::System(_)
        | Accepts::Profiles(ProfilesAccept::Play { .. }) => true,
        Accepts::Button(dialog) => dialog.focus == DialogButton::Confirm,
        _ => false,
    }
}

/// Puts `value` in `place`; false without one.
fn put<T>(value: Option<T>, place: &mut T) -> bool {
    value.map(|value| *place = value).is_some()
}
