//! Settings > Network: the list of the Wi-Fi networks, and how one is joined
//! (`docs/design/content.md`, "Network").

use hearth_design::sounds::Sound;
use hearth_design::text_entry::{Charset, Kind, Limit, Request};
use hearth_wireless::network::{
    Command, Event, Failure, Link, Network, NetworkId, Passphrase, Refusal, Security, Ssid, State,
    Wifi, WiredLink,
};

use super::{
    Confirm, Effect, NetworkRow, NoticeKind, Place, SPINNER_MINIMUM_MS, Section, SettingsRow,
    Shell, Sleep, Subject, TextSubject,
};

/// Without a network in range after this long, the list says that there is
/// none; the search goes on.
pub const SEARCH_MS: u64 = 10_000;

/// The networks of the console, and what the player does with them.
#[derive(Debug, Clone, Default)]
pub(super) struct Networks {
    /// None while nothing can be told of them.
    state: Option<State>,
    /// While the section shows Wi-Fi networks.
    list: Option<List>,
    /// The network whose row had the focus when the list closed.
    left: Option<NetworkId>,
    /// Whether the console was asked to look for networks regularly.
    scanning: bool,
    join: Option<Join>,
}

/// The networks that the console is connected to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Connections {
    wifi: Option<NetworkId>,
    cable: bool,
}

impl Connections {
    pub(super) fn any(&self) -> bool {
        self.wifi.is_some() || self.cable
    }
}

impl Networks {
    /// What connects the console, once it is known.
    pub(super) fn connections(&self) -> Option<Connections> {
        let state = self.state.as_ref()?;
        let wifi = state
            .wifi
            .as_ref()
            .and_then(|wifi| wifi.connection.as_ref());
        Some(Connections {
            wifi: wifi
                .filter(|connection| connection.link == Link::Connected)
                .map(|connection| connection.network.clone()),
            cable: state
                .wired
                .is_some_and(|wired| wired.link == WiredLink::Connected),
        })
    }
}

/// The rows of the networks. None moves once they are sorted.
#[derive(Debug, Clone)]
struct List {
    since_ms: u64,
    searched: bool,
    sorted: bool,
    rows: Vec<Network>,
}

impl List {
    /// Takes in the networks now known. `hold` keeps new ones out, so that
    /// what is under the list stays in place. Gives the rows that went, the
    /// last first: those of networks out of range and forgotten.
    fn update(&mut self, networks: &[Network], hold: bool, now_ms: u64) -> Vec<usize> {
        self.searched |= now_ms >= self.since_ms + SEARCH_MS;
        if !self.sorted {
            let found = networks.iter().any(|network| network.signal.is_some());
            // The list opens with the networks known, or its spinner stays.
            let waits = self.since_ms < now_ms && now_ms < self.since_ms + SPINNER_MINIMUM_MS;
            if !hold && !waits && (found || self.searched) {
                self.rows = networks.to_vec();
                self.sorted = true;
            }
            return Vec::new();
        }
        let mut gone = Vec::new();
        for (index, row) in self.rows.iter_mut().enumerate().rev() {
            match networks.iter().find(|network| network.id == row.id) {
                Some(network) => row.clone_from(network),
                None if row.known && row.signal.is_none() => gone.push(index),
                None => {
                    row.signal = None;
                    row.known = false;
                }
            }
        }
        for &index in &gone {
            self.rows.remove(index);
        }
        if !hold {
            for network in networks {
                if self.rows.iter().all(|row| row.id != network.id) {
                    self.rows.push(network.clone());
                }
            }
        }
        gone
    }
}

/// What takes the place of an empty list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Search {
    Searching,
    NothingInRange,
}

/// What a network is to the console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    New,
    /// Joined before, and in range.
    Known,
    OutOfRange,
    Connecting,
    Connected,
    /// It asks for a user account, which the console cannot give.
    NeedsAccount,
    /// Its protection is too old for the console to join it.
    TooOld,
}

impl Standing {
    /// What A tells on the row of a network that the console cannot join.
    fn refusal(self) -> Option<NoticeKind> {
        match self {
            Self::NeedsAccount => Some(NoticeKind::NetworkNeedsAccount),
            Self::TooOld => Some(NoticeKind::NetworkTooOld),
            _ => None,
        }
    }
}

/// A network the player wants to join, from the choice of it to its end.
#[derive(Debug, Clone)]
struct Join {
    target: Target,
    /// The one typed; none for an open network and for a known one, whose own
    /// is used.
    passphrase: Option<Passphrase>,
    since_ms: u64,
    /// Held while the spinner of the dialog has not shown long enough.
    end: Option<End>,
    failed: Option<JoinError>,
}

/// What a join, or the search of its network by name, came to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum End {
    Joined,
    Found(NetworkId),
    PassphraseNeeded,
    WrongPassphrase,
    Failed(JoinError),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Target {
    /// A network that does not show its name, to be looked for first.
    Named(Ssid),
    Network(NetworkId),
}

impl Target {
    fn ssid(&self) -> &Ssid {
        match self {
            Self::Named(ssid) => ssid,
            Self::Network(network) => &network.ssid,
        }
    }
}

/// Why a join failed, as its dialog tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JoinError {
    OutOfRange,
    /// No network has the name typed.
    NameNotFound,
    LessProtected,
    NoAddress,
    Other,
}

impl Networks {
    pub(super) fn wifi(&self) -> Option<&Wifi> {
        self.state.as_ref()?.wifi.as_ref()
    }

    pub(super) fn has_wired(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|state| state.wired.is_some())
    }

    /// How many networks the section lists; none while it lists none, Wi-Fi
    /// being off.
    pub(super) fn listed(&self) -> Option<usize> {
        self.list.as_ref().map(|list| list.rows.len())
    }

    fn network(&self, index: usize) -> Option<&Network> {
        self.list.as_ref()?.rows.get(index)
    }

    fn failure(&self) -> Option<(&NetworkId, Failure)> {
        let failure = self.wifi()?.failure.as_ref()?;
        Some((&failure.network, failure.reason))
    }

    fn link(&self, network: &NetworkId) -> Option<Link> {
        let connection = self.wifi()?.connection.as_ref()?;
        (connection.network == *network).then_some(connection.link)
    }

    fn standing(&self, network: &Network) -> Standing {
        match (network.id.security, self.link(&network.id)) {
            (Security::Enterprise, _) => Standing::NeedsAccount,
            (Security::Outdated, _) => Standing::TooOld,
            (_, Some(Link::Connected)) => Standing::Connected,
            (_, Some(Link::Connecting)) => Standing::Connecting,
            _ if !network.known => Standing::New,
            _ if network.signal.is_none() => Standing::OutOfRange,
            _ => Standing::Known,
        }
    }

    /// Hashes what tells where the player is, without the clock.
    #[cfg(test)]
    pub(super) fn hash_place(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        let list = self.list.as_ref();
        // The end of the search shows only without a row.
        list.map(|list| {
            let nothing_found = list.searched && list.rows.is_empty();
            (nothing_found, list.sorted, &list.rows)
        })
        .hash(hasher);
        self.left.hash(hasher);
        let join = self.join.as_ref();
        join.map(|join| (&join.target, &join.passphrase, &join.end, join.failed))
            .hash(hasher);
    }

    pub(super) fn next_deadline_ms(&self, now_ms: u64) -> Option<u64> {
        let list = self.list.as_ref();
        let join = self.join.as_ref().filter(|join| join.end.is_some());
        [
            list.filter(|list| !list.sorted)
                .map(|list| list.since_ms + SPINNER_MINIMUM_MS),
            list.map(|list| list.since_ms + SEARCH_MS),
            join.map(|join| join.since_ms + SPINNER_MINIMUM_MS),
        ]
        .into_iter()
        .flatten()
        .filter(|&deadline| deadline > now_ms)
        .min()
    }
}

impl Shell {
    /// Whether the console is connected by Wi-Fi.
    pub fn wifi_connected(&self) -> bool {
        self.networks
            .wifi()
            .and_then(|wifi| wifi.connection.as_ref())
            .is_some_and(|connection| connection.link == Link::Connected)
    }

    /// Whether the console is on a network, by cable or Wi-Fi.
    pub(super) fn connected(&self) -> bool {
        self.wifi_connected() || self.wired().1
    }

    pub fn wifi_on(&self) -> bool {
        self.networks
            .wifi()
            .is_some_and(|wifi| wifi.enabled && !wifi.hardware_blocked)
    }

    /// Whether a switch of the device keeps Wi-Fi off.
    pub fn wifi_blocked(&self) -> bool {
        self.networks
            .wifi()
            .is_some_and(|wifi| wifi.hardware_blocked)
    }

    /// Whether the wired connection is on, and whether a cable connects the
    /// console.
    pub fn wired(&self) -> (bool, bool) {
        self.networks
            .state
            .as_ref()
            .and_then(|state| state.wired)
            .map_or((false, false), |wired| {
                (wired.enabled, wired.link == WiredLink::Connected)
            })
    }

    /// The networks listed, in the order of their rows.
    pub fn networks(&self) -> impl Iterator<Item = (&Network, Standing)> {
        let rows = self.networks.list.iter().flat_map(|list| &list.rows);
        rows.map(|network| (network, self.networks.standing(network)))
    }

    /// What takes the place of the networks while none is listed.
    pub fn network_search(&self) -> Option<Search> {
        let list = self.networks.list.as_ref()?;
        let wifi = self.networks.wifi()?;
        let in_range = wifi.networks.iter().any(|it| it.signal.is_some());
        list.rows
            .is_empty()
            .then_some(if list.searched && !in_range {
                Search::NothingInRange
            } else {
                Search::Searching
            })
    }

    /// The network of the focused row, which is that of the page open from it.
    pub fn focused_network(&self) -> Option<(&Network, Standing)> {
        let Some(SettingsRow::Network(index)) = self.settings_row() else {
            return None;
        };
        let network = self.networks.network(index)?;
        Some((network, self.networks.standing(network)))
    }

    /// The network that the player joins, by its name.
    pub fn joined_name(&self) -> Option<String> {
        let join = self.networks.join.as_ref()?;
        Some(join.target.ssid().to_string())
    }

    /// Whether the player waits for a network to be found or joined.
    pub fn joins_network(&self) -> bool {
        self.network_dialog() == Some(Confirm::Joining)
    }

    /// Whether the join under way still looks for the name typed.
    pub fn looks_for_name(&self) -> bool {
        self.networks
            .join
            .as_ref()
            .is_some_and(|join| matches!(join.target, Target::Named(_)))
    }

    pub fn join_error(&self) -> Option<JoinError> {
        self.networks.join.as_ref()?.failed
    }

    pub(super) fn network_event(&mut self, event: Event) {
        match event {
            Event::State(state) => {
                let before = std::mem::replace(&mut self.networks.state, state);
                self.follow_join(before.and_then(|state| state.wifi));
            }
            Event::Found { ssid, network } => {
                let end = network.map_or(End::Failed(JoinError::NameNotFound), End::Found);
                self.end_join(&Target::Named(ssid), end);
            }
            Event::Refused(Command::Find(ssid), _) => {
                self.end_join(&Target::Named(ssid), End::Failed(JoinError::Other));
            }
            Event::Refused(Command::Join { network, .. }, refusal) => {
                let end = match refusal {
                    Refusal::PassphraseNeeded => End::PassphraseNeeded,
                    Refusal::OutOfRange => End::Failed(JoinError::OutOfRange),
                    Refusal::LessProtected => End::Failed(JoinError::LessProtected),
                    Refusal::Unavailable
                    | Refusal::Denied
                    | Refusal::Unsupported
                    | Refusal::Failed => End::Failed(JoinError::Other),
                };
                self.end_join(&Target::Network(network), end);
            }
            // The row still shows what is.
            Event::Refused(..) => {}
        }
    }

    /// Ends the join of `target`, if that is what the player waits for.
    fn end_join(&mut self, target: &Target, end: End) {
        if self.joins_network()
            && let Some(join) = &mut self.networks.join
            && join.target == *target
        {
            join.end.get_or_insert(end);
        }
    }

    /// Ends the join once its network is connected or has failed since
    /// `before`: the failure of the join before it may still show.
    fn follow_join(&mut self, before: Option<Wifi>) {
        let Some(Join {
            target: Target::Network(network),
            ..
        }) = &self.networks.join
        else {
            return;
        };
        let network = network.clone();
        let end = if self.networks.link(&network) == Some(Link::Connected) {
            End::Joined
        } else {
            let failed_before = before.is_some_and(|wifi| wifi.failure.is_some());
            match self.networks.failure() {
                Some((failed, reason)) if *failed == network && !failed_before => match reason {
                    Failure::WrongPassphrase => End::WrongPassphrase,
                    Failure::OutOfRange => End::Failed(JoinError::OutOfRange),
                    Failure::NoAddress => End::Failed(JoinError::NoAddress),
                    Failure::Other => End::Failed(JoinError::Other),
                },
                _ => return,
            }
        };
        self.end_join(&Target::Network(network), end);
    }

    /// Shows what the join came to, once its spinner has shown long enough.
    fn show_end_of_join(&mut self) -> Vec<Effect> {
        let now_ms = self.now_ms;
        let ended = self
            .networks
            .join
            .take_if(|join| join.end.is_some() && now_ms >= join.since_ms + SPINNER_MINIMUM_MS);
        let Some(mut join) = ended else {
            return Vec::new();
        };
        let end = join.end.take();
        let target = join.target.clone();
        self.networks.join = Some(join);
        // A was for the dialog.
        self.swallow_accept();
        match (end, target) {
            (Some(End::Found(network)), _) => return self.found(network),
            (Some(End::Joined), Target::Network(network)) => self.joined(&network),
            (Some(End::PassphraseNeeded), Target::Network(network)) => {
                self.ask_passphrase(network, false);
            }
            (Some(End::WrongPassphrase), Target::Network(network)) => {
                self.ask_passphrase(network, true);
                self.sound = Some(Sound::Error);
            }
            (Some(End::Failed(error)), _) => self.join_failed(error),
            _ => {}
        }
        Vec::new()
    }

    /// The network's row takes the focus.
    fn joined(&mut self, network: &NetworkId) {
        self.networks.join = None;
        self.show_settings_dialog(None);
        self.settings_screen.place = Place::Rows;
        self.update_networks(false);
        let row = self
            .networks()
            .position(|(listed, _)| listed.id == *network);
        if let Some(row) = row {
            self.settings_screen.focus(SettingsRow::Network(row));
        }
    }

    fn join_failed(&mut self, error: JoinError) {
        if let Some(join) = &mut self.networks.join {
            join.failed = Some(error);
            self.show_settings_dialog(Some(Confirm::JoinFailed));
            self.sound = Some(Sound::Error);
        }
    }

    /// Goes on with the network of the name typed.
    fn found(&mut self, id: NetworkId) -> Vec<Effect> {
        if self.networks.link(&id) == Some(Link::Connected) {
            self.joined(&id);
            return Vec::new();
        }
        let network = self
            .networks
            .wifi()
            .and_then(|wifi| wifi.networks.iter().find(|network| network.id == id))
            .cloned()
            .unwrap_or(Network {
                id,
                signal: None,
                known: false,
            });
        self.show_settings_dialog(None);
        self.choose(network)
    }

    /// Joins a network, once its password is known.
    fn choose(&mut self, network: Network) -> Vec<Effect> {
        if let Some(refusal) = self.networks.standing(&network).refusal() {
            self.networks.join = None;
            self.notify(refusal, Subject::Console);
            return Vec::new();
        }
        if network.id.security == Security::Passphrase && !network.known {
            self.ask_passphrase(network.id, false);
            return Vec::new();
        }
        self.join(Target::Network(network.id), None)
    }

    fn join(&mut self, target: Target, passphrase: Option<Passphrase>) -> Vec<Effect> {
        let command = match &target {
            Target::Named(ssid) => Command::Find(ssid.clone()),
            Target::Network(network) => Command::Join {
                network: network.clone(),
                passphrase: passphrase.clone(),
            },
        };
        self.networks.join = Some(Join {
            target,
            passphrase,
            since_ms: self.now_ms,
            end: None,
            failed: None,
        });
        self.show_settings_dialog(Some(Confirm::Joining));
        vec![Effect::Network(command)]
    }

    /// Asks for the password of a network, again when the last one is `wrong`.
    fn ask_passphrase(&mut self, network: NetworkId, wrong: bool) {
        let typed = self
            .networks
            .join
            .take()
            .and_then(|join| join.passphrase)
            .filter(|_| wrong);
        self.networks.join = Some(Join {
            target: Target::Network(network),
            passphrase: None,
            since_ms: self.now_ms,
            end: None,
            failed: None,
        });
        self.show_settings_dialog(None);
        let subject = if wrong {
            TextSubject::WrongPassword
        } else {
            TextSubject::NetworkPassword
        };
        let request = Request {
            text: typed.map_or_else(String::new, |typed| typed.as_str().to_owned()),
            kind: Kind::Password,
            min_chars: 8,
            max: Limit::Chars(63),
            charset: Charset::PrintableAscii,
        };
        self.ask_text(subject, request, Self::passphrase_typed);
    }

    fn passphrase_typed(&mut self, text: Option<String>) -> Vec<Effect> {
        let passphrase = text.and_then(|text| Passphrase::new(text).ok());
        match (self.networks.join.take(), passphrase) {
            (Some(join), Some(passphrase)) => self.join(join.target, Some(passphrase)),
            _ => Vec::new(),
        }
    }

    /// Asks for the name of a network that does not show it, from the one
    /// typed before.
    fn ask_network_name(&mut self, typed: String) {
        let request = Request {
            text: typed,
            kind: Kind::Text,
            min_chars: 1,
            max: Limit::Bytes(32),
            charset: Charset::Any,
        };
        self.ask_text(TextSubject::NetworkName, request, |shell, text| match text
            .and_then(|text| Ssid::new(text).ok())
        {
            Some(ssid) => shell.join(Target::Named(ssid), None),
            None => Vec::new(),
        });
    }

    /// "Try again" on the dialog of a failed join.
    pub(super) fn retry_join(&mut self) -> Vec<Effect> {
        let Some(join) = self.networks.join.take() else {
            return Vec::new();
        };
        if join.failed == Some(JoinError::NameNotFound) {
            self.show_settings_dialog(None);
            let typed = String::from_utf8_lossy(join.target.ssid().as_bytes());
            self.ask_network_name(typed.into_owned());
            return Vec::new();
        }
        self.join(join.target, join.passphrase)
    }

    /// A on the row of a network.
    pub(super) fn act_network(&mut self) -> Vec<Effect> {
        let Some((network, standing)) = self.focused_network() else {
            return Vec::new();
        };
        if network.known && standing.refusal().is_none() {
            self.settings_screen.place = Place::Network(NetworkRow::Connection);
            return Vec::new();
        }
        let network = network.clone();
        self.choose(network)
    }

    /// A on "Other network".
    pub(super) fn act_other_network(&mut self) -> Vec<Effect> {
        self.ask_network_name(String::new());
        Vec::new()
    }

    /// A on the page of a network. The console leaves its network at once, and
    /// asks before it forgets one.
    pub(super) fn act_network_page(&mut self, row: NetworkRow) -> Vec<Effect> {
        let Some((network, standing)) = self.focused_network() else {
            return Vec::new();
        };
        match row {
            NetworkRow::Connection if standing == Standing::Connected => {
                self.settings_screen.place = Place::Rows;
                vec![Effect::Network(Command::Disconnect)]
            }
            NetworkRow::Connection => {
                let network = network.id.clone();
                self.join(Target::Network(network), None)
            }
            NetworkRow::Forget => {
                self.show_settings_dialog(Some(Confirm::ForgetNetwork));
                Vec::new()
            }
        }
    }

    pub(super) fn forget_network(&mut self) -> Vec<Effect> {
        self.show_settings_dialog(None);
        self.settings_screen.place = Place::Rows;
        self.focused_network()
            .map(|(network, _)| Effect::Network(Command::Forget(network.id.clone())))
            .into_iter()
            .collect()
    }

    /// Switches Wi-Fi, unless a switch of the device keeps it off.
    pub(super) fn switch_wifi(&mut self) -> Vec<Effect> {
        if self.wifi_blocked() {
            self.notify(NoticeKind::WifiBlocked, Subject::Console);
            return Vec::new();
        }
        self.turn_wifi(!self.wifi_on())
    }

    pub(super) fn switch_wired(&mut self) -> Vec<Effect> {
        let (on, _) = self.wired();
        vec![Effect::Network(Command::SetWired(!on))]
    }

    /// The dialog about a network over Settings, under quick access or not.
    fn network_dialog(&self) -> Option<Confirm> {
        self.settings_dialog()
            .filter(|confirm| confirm.is_about_network())
    }

    /// Follows what the section shows after anything happened: its rows, the
    /// search for networks, and a join, which ends with its dialog.
    pub(super) fn follow_networks(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        // What the rows opened closes with them.
        if !self.wifi_on() {
            effects.extend(self.close_text_about_network());
            if self.network_dialog().is_some() {
                self.show_settings_dialog(None);
            }
        }
        let on_other_network = self.settings_screen.place() == Place::Rows
            && self.settings_row() == Some(SettingsRow::OtherNetwork);
        self.update_networks(on_other_network);
        let conditions = self.conditions();
        self.settings_screen.settle_section(conditions);
        let known = self
            .focused_network()
            .is_some_and(|(network, _)| network.known);
        if matches!(self.settings_screen.place(), Place::Network(_)) && !known {
            self.settings_screen.place = Place::Rows;
            if self.network_dialog() == Some(Confirm::ForgetNetwork) {
                self.show_settings_dialog(None);
            }
        }
        effects.extend(self.end_join_without_dialog());
        effects.extend(self.show_end_of_join());
        let scanning = self.networks.list.is_some()
            && self.networks.join.is_none()
            && self.sleep != Sleep::Asleep;
        if scanning != self.networks.scanning {
            self.networks.scanning = scanning;
            effects.push(Effect::Network(Command::Scan(scanning)));
        }
        effects
    }

    fn close_text_about_network(&mut self) -> Vec<Effect> {
        let about_network = self
            .text_entry()
            .is_some_and(|(subject, _)| subject.is_about_network());
        if about_network {
            self.answer_text(None)
        } else {
            Vec::new()
        }
    }

    fn end_join_without_dialog(&mut self) -> Option<Effect> {
        if self.asked_text.is_some() {
            return None;
        }
        let dialog = self.network_dialog();
        let ended = self
            .networks
            .join
            .take_if(|_| !matches!(dialog, Some(Confirm::Joining | Confirm::JoinFailed)))?;
        ended
            .failed
            .is_none()
            .then_some(Effect::Network(Command::CancelJoin))
    }

    /// Brings the rows up to date while the section shows Wi-Fi networks.
    /// Each time it opens, or that Wi-Fi is turned on, they are sorted anew.
    fn update_networks(&mut self, hold: bool) {
        let shown = self.settings_open()
            && self.settings_screen.section() == Section::Network
            && self.wifi_on();
        if !shown {
            if let Some(list) = self.networks.list.take() {
                self.networks.left = self
                    .settings_screen
                    .focused_network()
                    .and_then(|row| list.rows.into_iter().nth(row))
                    .map(|network| network.id);
            }
            return;
        }
        let now_ms = self.now_ms;
        let opens = self.networks.list.is_none();
        let list = self.networks.list.get_or_insert_with(|| List {
            since_ms: now_ms,
            searched: false,
            sorted: false,
            rows: Vec::new(),
        });
        let state = self.networks.state.as_ref();
        let networks = state
            .and_then(|state| state.wifi.as_ref())
            .map_or(&[][..], |wifi| &wifi.networks);
        for row in list.update(networks, hold, now_ms) {
            self.settings_screen.network_gone(row);
        }
        if opens {
            let left = self.networks.left.take();
            let row = left.and_then(|left| list.rows.iter().position(|row| row.id == left));
            self.settings_screen.networks_listed(row);
        }
    }
}
