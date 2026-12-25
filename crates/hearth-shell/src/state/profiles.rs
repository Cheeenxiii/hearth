//! The players: which profile is current, the Profiles screen with a
//! profile's page and the pictures, and "Who's playing?"
//! (`docs/design/content.md`, "Profiles"; `docs/design/experience.md`,
//! "Who's playing?").
//!
//! A change of profile takes effect once no game's unit is left, so an open
//! or closing game always belongs to the current profile. The library stores
//! what the player chooses, and its [`Report`] changes the state.

use std::collections::{BTreeSet, HashMap};

use hearth_design::avatars::{self, COLLECTIONS};
use hearth_design::sounds::Sound;
use hearth_design::text_entry::{self, Charset, Kind, Limit};
use hearth_design::themes;
use hearth_games::{GameId, ProfileId};
use hearth_library::{MAX_PROFILE_NAME, MAX_PROFILES, Play, Profile, ProfileName};

use super::home::step_in_grid;
use super::{
    Accepts, Act, AfterStop, Confirm, Dialog, Direction, Effect, MenuOver, NoticeKind,
    SPINNER_AFTER_MS, SPINNER_MINIMUM_MS, Screen, Shell, Subject, TextSubject, step_in,
};
use crate::profiles::{Player, Report, Request};

/// Where the focus is on the Profiles screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ProfilesPlace {
    /// On the row of profiles.
    #[default]
    Profiles,
    /// On the page of the profile focused there.
    Page,
    /// On the pictures, to change that profile's.
    Picture,
    /// On the pictures, to add a profile.
    New,
}

/// A row of a profile's page, in its order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ProfileRow {
    #[default]
    Name,
    Picture,
    Remove,
}

/// A tile of the row of profiles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Tile {
    Profile(ProfileId),
    #[default]
    Add,
}

/// A profile chosen, which is not the current one yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Choice {
    profile: ProfileId,
    since_ms: u64,
}

/// A spinner that shows on the tile of a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SpinnerShown {
    profile: ProfileId,
    since_ms: u64,
}

/// "Who's playing?", over home.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct WhoPlays {
    pub(super) game: usize,
    pub(super) profile: ProfileId,
}

/// What A does on the focused element of the Profiles screen, or of "Who's
/// playing?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProfilesAccept {
    /// Goes back to home, `profile` staying the current one.
    Keep {
        profile: ProfileId,
    },
    /// Makes the profile the current one, which closes the game open, if any.
    Choose {
        profile: ProfileId,
        open: Option<usize>,
    },
    Add,
    Row(ProfileRow),
    Picture(&'static str),
    Play {
        who: WhoPlays,
        open: Option<usize>,
    },
}

/// The profiles of the console and the Profiles screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profiles {
    /// As the library has them, oldest first.
    list: Vec<Profile>,
    /// None until the library is open.
    current: Option<ProfileId>,
    chosen: Option<Choice>,
    spinner: Option<SpinnerShown>,
    /// Whether the library is making a profile the current one.
    changing: bool,
    /// The profiles that the library is removing: they show no more.
    removing: BTreeSet<ProfileId>,
    /// The picture of the profile that the library is adding.
    adding: Option<&'static str>,
    /// The theme that the library is storing, and whose it is: it shows already.
    theming: Option<(ProfileId, &'static str)>,
    /// How the view words the name of a player who chose none, `%1` its
    /// number.
    default_name: String,
    /// The history of the current profile, while home keeps still for a
    /// launch.
    next_history: Option<HashMap<GameId, Play>>,
    pub(super) place: ProfilesPlace,
    tile: Tile,
    row: ProfileRow,
    /// The tab of the pictures that shows, by its place in [`COLLECTIONS`].
    collection: usize,
    /// The focused picture, by its place in that tab.
    picture: usize,
    /// Columns of the pictures, as the view lays them out.
    picture_columns: usize,
}

impl Profiles {
    /// `list` holds `current`, and is in the order the profiles were created.
    pub(super) fn load(&mut self, list: Vec<Profile>, current: ProfileId) {
        self.list = list;
        self.current = Some(current);
        self.tile = Tile::Profile(current);
    }

    /// A session was recorded for the current profile: a history that waits to
    /// show gets it too.
    pub(super) fn played(&mut self, game: GameId, play: Play) {
        if let Some(history) = &mut self.next_history {
            history.insert(game, play);
        }
    }

    /// The profiles shown, oldest first.
    pub fn listed(&self) -> impl Iterator<Item = &Profile> {
        self.list
            .iter()
            .filter(|profile| !self.removing.contains(&profile.id))
    }

    fn ids(&self) -> Vec<ProfileId> {
        self.listed().map(|profile| profile.id).collect()
    }

    fn position(&self, id: ProfileId) -> Option<usize> {
        self.listed().position(|profile| profile.id == id)
    }

    fn several(&self) -> bool {
        self.listed().count() > 1
    }

    /// The current profile: the oldest left while the library removes the
    /// one that was.
    pub fn current(&self) -> Option<ProfileId> {
        self.current
            .filter(|current| !self.removing.contains(current))
            .or_else(|| self.listed().next().map(|oldest| oldest.id))
    }

    /// The place of the current profile among those shown.
    pub fn current_index(&self) -> usize {
        self.current().and_then(|id| self.position(id)).unwrap_or(0)
    }

    pub fn place(&self) -> ProfilesPlace {
        self.place
    }

    /// Whether the row of profiles ends with "Add a profile".
    pub fn add_tile(&self) -> bool {
        self.listed().count() < MAX_PROFILES
    }

    /// The tiles of the row of profiles.
    fn tiles(&self) -> Vec<Tile> {
        self.listed()
            .map(|profile| Tile::Profile(profile.id))
            .chain(self.add_tile().then_some(Tile::Add))
            .collect()
    }

    /// The focused tile, by its place in the row.
    pub fn focus(&self) -> usize {
        let tiles = self.tiles();
        tiles
            .iter()
            .position(|&tile| tile == self.tile)
            .unwrap_or(tiles.len().saturating_sub(1))
    }

    /// The theme of the current profile, by its place in [`themes::THEMES`].
    pub fn theme(&self) -> usize {
        let current = self.current();
        let chosen = self
            .theming
            .filter(|&(profile, _)| Some(profile) == current);
        let stored = || {
            let profile = self.listed().find(|profile| Some(profile.id) == current);
            profile.map_or("", |profile| &profile.theme)
        };
        themes::position(chosen.map_or_else(stored, |(_, theme)| theme))
    }

    /// The profile whose tile is focused, or whose page shows.
    pub fn focused(&self) -> Option<&Profile> {
        self.listed().nth(self.focus())
    }

    pub(super) fn set_default_name(&mut self, wording: String) {
        self.default_name = wording;
    }

    /// The name that the view shows for the focused profile.
    pub(super) fn focused_name(&self) -> Option<String> {
        self.focused().map(|profile| self.shown_name(profile))
    }

    /// The name that the view shows for the current profile.
    pub(super) fn current_name(&self) -> Option<String> {
        let current = self.current();
        self.listed()
            .find(|profile| Some(profile.id) == current)
            .map(|profile| self.shown_name(profile))
    }

    fn shown_name(&self, profile: &Profile) -> String {
        match &profile.name {
            ProfileName::Default(number) => self.default_name.replace("%1", &number.to_string()),
            ProfileName::Chosen(name) => name.clone(),
        }
    }

    /// The picture of the profile that the library is adding.
    pub fn adding(&self) -> Option<&'static str> {
        self.adding
    }

    /// The tab of the pictures that shows, by its place in [`COLLECTIONS`].
    pub fn collection(&self) -> usize {
        self.collection
    }

    /// The focused picture, by its place in that tab.
    pub fn picture(&self) -> usize {
        self.picture
    }

    fn pictures(&self) -> &'static [&'static str] {
        COLLECTIONS
            .get(self.collection)
            .map_or(&[], |collection| collection.pictures)
    }

    pub(super) fn set_picture_columns(&mut self, columns: usize) {
        self.picture_columns = columns;
    }

    /// The profile chosen, while it waits to become the current one.
    pub(super) fn waiting(&self) -> Option<ProfileId> {
        self.chosen.map(|choice| choice.profile)
    }

    /// Who plays the next game unless the player says otherwise: the profile
    /// that waits to become the current one, if any.
    pub fn next_index(&self) -> usize {
        self.next().and_then(|id| self.position(id)).unwrap_or(0)
    }

    fn next(&self) -> Option<ProfileId> {
        self.waiting().or_else(|| self.current())
    }

    /// Chooses who plays from now on, in place of an earlier choice that
    /// waits.
    fn choose(&mut self, profile: ProfileId, now_ms: u64) {
        if self.chosen.is_some_and(|choice| choice.profile == profile) {
            return;
        }
        self.chosen = (self.changing || Some(profile) != self.current()).then_some(Choice {
            profile,
            since_ms: now_ms,
        });
    }

    /// Drops a choice that waits for a game to end.
    pub(super) fn drop_choice(&mut self) {
        self.chosen = None;
    }

    /// Whether the current profile is the one chosen, with its history known
    /// and stored in the library: a game may start for it.
    pub(super) fn settled(&self) -> bool {
        let leaving = self
            .current
            .is_some_and(|current| self.removing.contains(&current));
        self.chosen.is_none() && !self.changing && !leaving
    }

    /// The profile whose tile shows the spinner, by its place in the row: a
    /// choice that waits long, and for `SPINNER_MINIMUM_MS` once shown.
    pub fn spinner(&self) -> Option<usize> {
        self.position(self.spinner?.profile)
    }

    /// Shows or hides the spinner as the time says.
    pub(super) fn follow_spinner(&mut self, now_ms: u64) {
        let due = self
            .chosen
            .filter(|choice| choice.since_ms + SPINNER_AFTER_MS <= now_ms);
        if let Some(choice) = due {
            if self
                .spinner
                .is_none_or(|shown| shown.profile != choice.profile)
            {
                self.spinner = Some(SpinnerShown {
                    profile: choice.profile,
                    since_ms: now_ms,
                });
            }
        } else {
            self.spinner
                .take_if(|shown| shown.since_ms + SPINNER_MINIMUM_MS <= now_ms);
        }
    }

    /// When the spinner shows or hides next.
    pub(super) fn next_deadline_ms(&self) -> Option<u64> {
        let waits = |shown: &SpinnerShown| {
            self.chosen
                .is_some_and(|choice| choice.profile == shown.profile)
        };
        let shows = self
            .chosen
            .filter(|_| !self.spinner.as_ref().is_some_and(waits))
            .map(|choice| choice.since_ms + SPINNER_AFTER_MS);
        let hides = self
            .spinner
            .filter(|shown| !waits(shown))
            .map(|shown| shown.since_ms + SPINNER_MINIMUM_MS);
        shows.into_iter().chain(hides).min()
    }

    /// Shows the row of profiles, the current one focused.
    fn open(&mut self) {
        self.place = ProfilesPlace::Profiles;
        self.tile = self.current().map_or(Tile::Add, Tile::Profile);
    }

    /// Opens the pictures on the one the focused profile has, in its tab, or
    /// on the first one of the first tab.
    pub(super) fn open_pictures(&mut self, place: ProfilesPlace) {
        let avatar = match place {
            ProfilesPlace::Picture => self.focused().map(|profile| profile.avatar.as_str()),
            _ => None,
        };
        (self.collection, self.picture) = avatar.and_then(avatars::position).unwrap_or((0, 0));
        self.place = place;
    }

    /// Shows another tab of the pictures, its first one focused; false
    /// without such a tab.
    fn show_collection(&mut self, collection: Option<usize>) -> bool {
        let Some(collection) = collection.filter(|&index| index < COLLECTIONS.len()) else {
            return false;
        };
        (self.collection, self.picture) = (collection, 0);
        true
    }

    /// Moves within what shows; false at an edge.
    fn move_focus(&mut self, direction: Direction, rows: &[ProfileRow]) -> bool {
        let sideways = matches!(direction, Direction::Left | Direction::Right);
        match self.place {
            ProfilesPlace::Profiles if sideways => {
                let tiles = self.tiles();
                let focused = tiles.get(self.focus()).copied();
                step_in(&tiles, focused, direction)
                    .inspect(|&tile| self.tile = tile)
                    .is_some()
            }
            ProfilesPlace::Page if !sideways => step_in(rows, Some(self.row), direction)
                .inspect(|&row| self.row = row)
                .is_some(),
            ProfilesPlace::Profiles | ProfilesPlace::Page => false,
            ProfilesPlace::Picture | ProfilesPlace::New => step_in_grid(
                self.picture,
                self.pictures().len(),
                self.picture_columns.max(1),
                direction,
            )
            .inspect(|&picture| self.picture = picture)
            .is_some(),
        }
    }
}

impl Shell {
    pub fn profiles(&self) -> &Profiles {
        &self.profiles
    }

    /// Whether the Profiles screen shows, under quick access or not.
    pub fn profiles_open(&self) -> bool {
        matches!(
            self.screen,
            Screen::Profiles { .. }
                | Screen::QuickAccess {
                    over: MenuOver::Profiles { .. },
                    ..
                }
        )
    }

    /// The rows of the page of the focused profile. The last profile cannot
    /// be removed, nor the one whose game's unit is alive.
    pub fn profile_rows(&self) -> Vec<ProfileRow> {
        let focused = self.profiles.focused().map(|profile| profile.id);
        let in_game =
            focused == self.profiles.current() && (self.session.is_some() || self.recovering);
        let mut rows = vec![ProfileRow::Name, ProfileRow::Picture];
        if self.profiles.several() && !in_game {
            rows.push(ProfileRow::Remove);
        }
        rows
    }

    /// The focused row of that page.
    pub fn profile_row(&self) -> ProfileRow {
        let row = self.profiles.row;
        if self.profile_rows().contains(&row) {
            row
        } else {
            ProfileRow::Name
        }
    }

    /// The game that "Who's playing?" asks about, and the profile focused
    /// there, by its place in the row; none while it is closed.
    pub fn who_plays(&self) -> Option<(usize, usize)> {
        let who = self.who_plays?;
        Some((who.game, self.profiles.position(who.profile)?))
    }

    pub(super) fn open_profiles(&mut self) {
        self.profiles.open();
        self.screen = Screen::Profiles { dialog: None };
    }

    /// Asks who plays `game` before it starts; false with one profile.
    pub(super) fn ask_who_plays(&mut self, game: usize) -> bool {
        self.who_plays = self
            .profiles
            .next()
            .filter(|_| self.profiles.several())
            .map(|profile| WhoPlays { game, profile });
        self.who_plays.is_some()
    }

    /// The launch that starts closes "Who's playing?": who was chosen there
    /// plays from now on.
    pub(super) fn take_who_plays(&mut self) {
        if let Some(who) = self.who_plays.take() {
            self.profiles.choose(who.profile, self.now_ms);
        }
    }

    pub(super) fn profiles_accept(&self) -> Option<ProfilesAccept> {
        if let Some(who) = self.who_plays {
            return Some(ProfilesAccept::Play {
                who,
                open: self.open_game(),
            });
        }
        match self.profiles.place {
            ProfilesPlace::Profiles => match self.profiles.focused().map(|profile| profile.id) {
                Some(profile) if Some(profile) == self.profiles.current() => {
                    Some(ProfilesAccept::Keep { profile })
                }
                Some(profile) => Some(ProfilesAccept::Choose {
                    profile,
                    open: self.open_game(),
                }),
                None => Some(ProfilesAccept::Add),
            },
            ProfilesPlace::Page => Some(ProfilesAccept::Row(self.profile_row())),
            ProfilesPlace::Picture | ProfilesPlace::New => self
                .profiles
                .pictures()
                .get(self.profiles.picture)
                .copied()
                .map(ProfilesAccept::Picture),
        }
    }

    /// Focuses the profile at `index` of "Who's playing?"; false for none.
    pub(super) fn focus_who_plays(&mut self, index: usize) -> bool {
        let profile = self.profiles.ids().get(index).copied();
        let Some((who, profile)) = self.who_plays.as_mut().zip(profile) else {
            return false;
        };
        who.profile = profile;
        true
    }

    pub(super) fn act_who_plays(
        &mut self,
        who: WhoPlays,
        action: Act,
        repeat: bool,
    ) -> Vec<Effect> {
        match action {
            Act::Move(direction @ (Direction::Left | Direction::Right)) => {
                match step_in(&self.profiles.ids(), Some(who.profile), direction) {
                    Some(profile) => {
                        self.who_plays = Some(WhoPlays { profile, ..who });
                        Vec::new()
                    }
                    None => self.boundary(Some(direction), repeat),
                }
            }
            Act::Move(direction) => self.boundary(Some(direction), repeat),
            Act::Accept => self.accept_profiles(),
            Act::Back => {
                self.who_plays = None;
                Vec::new()
            }
        }
    }

    /// B goes up one place: from the pictures to what opened them, from the
    /// page to the row, and from there to home.
    pub(super) fn act_profiles(&mut self, action: Act, repeat: bool) -> Vec<Effect> {
        match (action, self.profiles.place) {
            (Act::Accept, _) => return self.accept_profiles(),
            (Act::Back, ProfilesPlace::Profiles) => self.screen = Screen::HOME,
            (Act::Back, ProfilesPlace::Page | ProfilesPlace::New) => {
                self.profiles.place = ProfilesPlace::Profiles;
            }
            (Act::Back, ProfilesPlace::Picture) => self.close_pictures(),
            (Act::Move(direction), _) => {
                let rows = self.profile_rows();
                if !self.profiles.move_focus(direction, &rows) {
                    return self.boundary(Some(direction), repeat);
                }
            }
        }
        Vec::new()
    }

    /// Whether the Profiles screen has the focus, no dialog nor menu over it.
    fn profiles_in_front(&self) -> bool {
        self.screen == Screen::Profiles { dialog: None } && !self.system_layer_open()
    }

    /// Y on a profile of the row opens its page; false when nothing opens.
    pub(super) fn edit_profile(&mut self) -> bool {
        let edits = self.profiles_in_front()
            && self.profiles.place == ProfilesPlace::Profiles
            && self.profiles.focused().is_some();
        if edits {
            self.profiles.row = ProfileRow::Name;
            self.profiles.place = ProfilesPlace::Page;
        }
        edits
    }

    /// L1 and R1 on the pictures show the tab on the side `direction`.
    pub(super) fn change_avatar_tab(&mut self, direction: Direction) -> Vec<Effect> {
        let on_pictures = matches!(
            self.profiles.place,
            ProfilesPlace::Picture | ProfilesPlace::New
        );
        let in_front = self.profiles_in_front()
            || self.screen == Screen::FirstBoot && !self.system_layer_open();
        if !on_pictures || !in_front {
            return Vec::new();
        }
        let collection = match direction {
            Direction::Left => self.profiles.collection.checked_sub(1),
            _ => self.profiles.collection.checked_add(1),
        };
        if self.profiles.show_collection(collection) {
            self.stop_repeat();
            self.sound = self.move_sound(false);
            Vec::new()
        } else {
            self.sound = Some(Sound::Boundary);
            self.boundary(Some(direction), false)
        }
    }

    fn accept_profiles(&mut self) -> Vec<Effect> {
        let Some(accept) = self.profiles_accept() else {
            return Vec::new();
        };
        match accept {
            ProfilesAccept::Keep { profile } => {
                self.profiles.choose(profile, self.now_ms);
                self.enter_home();
            }
            // The game a previous shell left may still be adopted.
            ProfilesAccept::Choose { .. } if self.recovering => {}
            ProfilesAccept::Choose {
                profile,
                open: Some(_),
            } => {
                self.screen = Screen::Profiles {
                    dialog: Some(Dialog::new(Confirm::SwitchProfile { to: profile })),
                };
            }
            ProfilesAccept::Choose {
                profile,
                open: None,
            } => {
                self.profiles.choose(profile, self.now_ms);
                return self.change_profile();
            }
            ProfilesAccept::Add => {
                // The library may be adding the last one already.
                if self.profiles.listed().count() + self.profiles.adding.iter().count()
                    >= MAX_PROFILES
                {
                    return self.boundary(None, false);
                }
                self.profiles.open_pictures(ProfilesPlace::New);
            }
            ProfilesAccept::Row(ProfileRow::Name) => self.ask_name(),
            ProfilesAccept::Row(ProfileRow::Picture) => {
                self.profiles.open_pictures(ProfilesPlace::Picture);
            }
            ProfilesAccept::Row(ProfileRow::Remove) => {
                self.screen = Screen::Profiles {
                    dialog: Some(Dialog::new(Confirm::RemoveProfile)),
                };
            }
            ProfilesAccept::Picture(avatar) => return self.choose_picture(avatar),
            ProfilesAccept::Play { who, .. } => return self.play(who.game),
        }
        Vec::new()
    }

    /// The pictures of a profile that exists give way to what opened them: its
    /// page, or its step of the first boot.
    fn close_pictures(&mut self) {
        self.profiles.place = if self.first_boot.is_some() {
            ProfilesPlace::Profiles
        } else {
            ProfilesPlace::Page
        };
    }

    /// The picture is that of a new profile, or of the one the pictures opened
    /// for. The pictures stay until the library has added the new one.
    fn choose_picture(&mut self, avatar: &'static str) -> Vec<Effect> {
        let request = if self.profiles.place == ProfilesPlace::New {
            if self.profiles.adding.is_some() {
                return self.boundary(None, false);
            }
            self.profiles.adding = Some(avatar);
            Request::Add { avatar }
        } else {
            self.close_pictures();
            let Some(profile) = self.profiles.focused().map(|profile| profile.id) else {
                return Vec::new();
            };
            Request::SetAvatar { profile, avatar }
        };
        vec![Effect::Profile(request)]
    }

    /// Gives the current profile the theme at `index`.
    pub(super) fn choose_theme(&mut self, index: usize) -> Vec<Effect> {
        let theme = themes::THEMES.get(index).map(|theme| theme.name);
        self.profiles.theming = self.profiles.current().zip(theme);
        let set = |(profile, theme)| Effect::Profile(Request::SetTheme { profile, theme });
        self.profiles.theming.map(set).into_iter().collect()
    }

    /// Asks for the name of the focused profile, from the one that shows.
    pub(super) fn ask_name(&mut self) {
        let request = text_entry::Request {
            text: self.profiles.focused_name().unwrap_or_default(),
            kind: Kind::Name,
            min_chars: 1,
            max: Limit::Chars(MAX_PROFILE_NAME),
            charset: Charset::Any,
        };
        self.ask_text(TextSubject::Name, request, Self::name_profile);
    }

    /// Text entry gave back a name for the focused profile. The name that
    /// shows stays as it is: a default one goes on following the language.
    fn name_profile(&mut self, name: Option<String>) -> Vec<Effect> {
        let Some(name) = name.filter(|name| Some(name) != self.profiles.focused_name().as_ref())
        else {
            return Vec::new();
        };
        let Some(profile) = self.profiles.focused().map(|profile| profile.id) else {
            return Vec::new();
        };
        vec![Effect::Profile(Request::Rename { profile, name })]
    }

    /// The player confirmed that the open game closes for `profile` to become
    /// the current one, once it has ended.
    pub(super) fn close_and_switch(&mut self, profile: ProfileId) -> Vec<Effect> {
        self.dismiss_dialog();
        self.profiles.choose(profile, self.now_ms);
        let Some(session) = &mut self.session else {
            return self.change_profile();
        };
        session.stopping = Some(AfterStop::Home);
        vec![Effect::StopGame]
    }

    /// The player confirmed that the profile whose page shows goes, with its
    /// saves and its history.
    pub(super) fn remove_profile(&mut self) -> Vec<Effect> {
        self.dismiss_dialog();
        let profiles = &mut self.profiles;
        let ids = profiles.ids();
        let index = profiles.focus();
        let Some(&removed) = ids.get(index) else {
            return Vec::new();
        };
        let next = ids
            .get(index + 1)
            .or(index.checked_sub(1).and_then(|i| ids.get(i)));
        if let Some(&next) = next {
            profiles.tile = Tile::Profile(next);
        }
        profiles.place = ProfilesPlace::Profiles;
        profiles.removing.insert(removed);
        profiles.chosen.take_if(|choice| choice.profile == removed);
        vec![Effect::Profile(Request::Remove(removed))]
    }

    /// Has the library make the profile chosen the current one, unless a
    /// game's unit is left: its end calls this again.
    pub(super) fn change_profile(&mut self) -> Vec<Effect> {
        match self.profiles.chosen {
            Some(choice) if self.session.is_none() && !self.profiles.changing => {
                self.profiles.changing = true;
                vec![Effect::Profile(Request::MakeCurrent(choice.profile))]
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn profile_reported(&mut self, report: Report) -> Vec<Effect> {
        match report {
            Report::Added(profile) => {
                self.profiles.adding = None;
                let added = Tile::Profile(profile.id);
                self.profiles.list.push(profile);
                if self.profiles_open() && self.profiles.place == ProfilesPlace::New {
                    self.profiles.place = ProfilesPlace::Profiles;
                    self.profiles.tile = added;
                    self.ask_name();
                } else if self.profiles.tile == Tile::Add
                    && self.profiles.place == ProfilesPlace::Profiles
                {
                    self.profiles.tile = added;
                }
                Vec::new()
            }
            Report::Renamed { profile, name } => {
                for listed in &mut self.profiles.list {
                    if listed.id == profile {
                        listed.name = ProfileName::Chosen(name.clone());
                    }
                }
                Vec::new()
            }
            Report::AvatarSet { profile, avatar } => {
                for listed in &mut self.profiles.list {
                    if listed.id == profile {
                        avatar.clone_into(&mut listed.avatar);
                    }
                }
                Vec::new()
            }
            Report::ThemeSet { profile, theme } => {
                self.profiles
                    .theming
                    .take_if(|chosen| *chosen == (profile, theme));
                for listed in &mut self.profiles.list {
                    if listed.id == profile {
                        theme.clone_into(&mut listed.theme);
                    }
                }
                Vec::new()
            }
            Report::Removed { profile, player } => {
                self.profiles.list.retain(|listed| listed.id != profile);
                self.profiles.removing.remove(&profile);
                let mut effects = player.map_or(Vec::new(), |player| self.player_changed(player));
                effects.extend(self.continue_launch());
                effects
            }
            Report::MadeCurrent(player) => self.made_current(player),
            Report::Failed(request) => self.profile_failed(request),
        }
    }

    fn made_current(&mut self, player: Player) -> Vec<Effect> {
        self.profiles.changing = false;
        self.profiles
            .chosen
            .take_if(|choice| choice.profile == player.profile);
        let mut effects = self.player_changed(player);
        if !self.profiles.settled() {
            // The player chose again meanwhile.
            effects.extend(self.change_profile());
            return effects;
        }
        if self.current_launch().is_some() {
            effects.extend(self.continue_launch());
            return effects;
        }
        // The game that a panel or "Who's playing?" is about keeps the focus.
        if self.who_plays.is_none() && self.options().is_none() {
            self.home.focus_first();
        }
        if self.profiles_open() {
            self.home.show_recent(0);
            self.screen = match self.screen {
                Screen::QuickAccess { .. } => Screen::QuickAccess {
                    over: MenuOver::HOME,
                    dialog: None,
                },
                _ => Screen::HOME,
            };
            self.forget_gone_entry();
        }
        effects
    }

    /// The library could not do what the player chose: what waited for it
    /// does not happen.
    fn profile_failed(&mut self, request: Request) -> Vec<Effect> {
        let profiles = &mut self.profiles;
        let kind = match request {
            Request::Add { .. } => {
                profiles.adding = None;
                NoticeKind::ProfileNotAdded
            }
            Request::SetTheme { profile, theme } => {
                profiles
                    .theming
                    .take_if(|chosen| *chosen == (profile, theme));
                NoticeKind::ProfileNotChanged
            }
            Request::SetAvatar { .. } | Request::Rename { .. } => NoticeKind::ProfileNotChanged,
            Request::Remove(profile) => {
                profiles.removing.remove(&profile);
                NoticeKind::ProfileNotRemoved
            }
            Request::MakeCurrent(profile) => {
                profiles.changing = false;
                profiles.chosen.take_if(|choice| choice.profile == profile);
                NoticeKind::ProfileNotChanged
            }
        };
        self.notify(kind, Subject::Profiles);
        if !self.profiles.settled() {
            return self.change_profile();
        }
        if self.session.is_none() && self.current_launch().is_some() {
            self.leave_launch();
        }
        Vec::new()
    }

    /// Another profile is the current one, with its history of the games.
    fn player_changed(&mut self, player: Player) -> Vec<Effect> {
        self.profiles.current = Some(player.profile);
        self.profiles.next_history = Some(player.history);
        self.show_next_history()
    }

    /// Shows the history of a new current profile, once home does not keep
    /// still for a launch, which it does until the game hides it. The focus of
    /// the recent row stays on its game, or goes to the first slot when the
    /// row does not show it any more.
    pub(super) fn show_next_history(&mut self) -> Vec<Effect> {
        let game_in_front = matches!(self.foreground, Some(Some(_)));
        if self.current_launch().is_some() || (self.screen.shows_the_game() && !game_in_front) {
            return Vec::new();
        }
        let Some(history) = self.profiles.next_history.take() else {
            return Vec::new();
        };
        let focused = self.recent().slot(self.home.recent_focus);
        let in_tab = self.focused_in_library();
        self.library.set_history(history);
        self.home.library_focus = 0;
        self.follow_in_tab(in_tab);
        if let Some(super::Slot::Game(_)) = focused {
            self.home.recent_focus = 0;
            self.follow_in_row(focused);
        }
        vec![Effect::HistoryChanged]
    }

    /// Starts the game that waited for its player to be the current profile.
    fn continue_launch(&mut self) -> Vec<Effect> {
        match self.current_launch() {
            Some(launch) if self.session.is_none() => self.begin(launch.game),
            _ => Vec::new(),
        }
    }

    pub(super) fn profiles_accepts(&self) -> Accepts {
        self.profiles_accept()
            .map_or(Accepts::Nothing, Accepts::Profiles)
    }
}
