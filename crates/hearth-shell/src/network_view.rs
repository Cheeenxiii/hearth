//! The part of the view that shows the networks (`docs/design/content.md`,
//! "Network").

use cxx_qt_lib::{QList, QMap, QMapPair_QString_QVariant, QString, QVariant};
use hearth_wireless::network::{Network, Security, Signal};

use crate::bridge::controller::ffi;
use crate::controller::ShellController;
use crate::state::{JoinError, Search, Shell, Standing};

#[derive(Clone, PartialEq)]
pub struct NetworkView {
    wired_on: bool,
    wired_connected: bool,
    wifi_on: bool,
    wifi_blocked: bool,
    wifi_connected: bool,
    networks: Vec<NetworkRowView>,
    search: ffi::NetworkSearch,
    /// Empty without a join.
    joined: String,
    joins: bool,
    looks_for_name: bool,
    join_error: ffi::JoinError,
}

#[derive(Clone, PartialEq)]
struct NetworkRowView {
    name: String,
    signal: i32,
    standing: ffi::NetworkStanding,
    known: bool,
    secured: bool,
}

impl NetworkView {
    pub fn of(shell: &Shell) -> Self {
        let (wired_on, wired_connected) = shell.wired();
        Self {
            wired_on,
            wired_connected,
            wifi_on: shell.wifi_on(),
            wifi_blocked: shell.wifi_blocked(),
            wifi_connected: shell.wifi_connected(),
            networks: shell
                .networks()
                .map(|(network, standing)| NetworkRowView::of(network, standing))
                .collect(),
            search: match shell.network_search() {
                None => ffi::NetworkSearch::NoSearch,
                Some(Search::Searching) => ffi::NetworkSearch::SearchingNetworks,
                Some(Search::NothingInRange) => ffi::NetworkSearch::NoNetworkInRange,
            },
            joined: shell.joined_name().unwrap_or_default(),
            joins: shell.joins_network(),
            looks_for_name: shell.looks_for_name(),
            join_error: match shell.join_error() {
                None => ffi::JoinError::NoJoinError,
                Some(JoinError::OutOfRange) => ffi::JoinError::JoinOutOfRange,
                Some(JoinError::NameNotFound) => ffi::JoinError::NameNotFound,
                Some(JoinError::LessProtected) => ffi::JoinError::LessProtected,
                Some(JoinError::NoAddress) => ffi::JoinError::NoAddress,
                Some(JoinError::Other) => ffi::JoinError::OtherJoinError,
            },
        }
    }

    /// As it follows `before`: the dialogs and the text entry about a join
    /// keep what they say while they fade out.
    pub fn after(mut self, before: &Self) -> Self {
        if self.joined.is_empty() {
            self.joined.clone_from(&before.joined);
        }
        if !self.joins {
            self.looks_for_name = before.looks_for_name;
        }
        if self.join_error == ffi::JoinError::NoJoinError {
            self.join_error = before.join_error;
        }
        self
    }
}

impl NetworkRowView {
    fn of(network: &Network, standing: Standing) -> Self {
        Self {
            name: network.id.ssid.to_string(),
            signal: match network.signal {
                None => 0,
                Some(Signal::Weak) => 1,
                Some(Signal::Fair) => 2,
                Some(Signal::Good) => 3,
            },
            standing: match standing {
                Standing::New => ffi::NetworkStanding::NewNetwork,
                Standing::Known => ffi::NetworkStanding::KnownNetwork,
                Standing::OutOfRange => ffi::NetworkStanding::NetworkOutOfRange,
                Standing::Connecting => ffi::NetworkStanding::ConnectingNetwork,
                Standing::Connected => ffi::NetworkStanding::ConnectedNetwork,
                Standing::NeedsAccount => ffi::NetworkStanding::AccountNetwork,
                Standing::TooOld => ffi::NetworkStanding::OutdatedNetwork,
            },
            known: network.known,
            secured: network.id.security == Security::Passphrase,
        }
    }
}

impl ShellController {
    pub(crate) fn wired_on(&self) -> bool {
        self.network_view().wired_on
    }

    pub(crate) fn wired_connected(&self) -> bool {
        self.network_view().wired_connected
    }

    pub(crate) fn wifi_on(&self) -> bool {
        self.network_view().wifi_on
    }

    pub(crate) fn wifi_blocked(&self) -> bool {
        self.network_view().wifi_blocked
    }

    pub(crate) fn wifi_connected(&self) -> bool {
        self.network_view().wifi_connected
    }

    pub(crate) fn networks(&self) -> QList<QVariant> {
        let mut networks = QList::default();
        for shown in &self.network_view().networks {
            let mut network = QMap::<QMapPair_QString_QVariant>::default();
            network.insert(
                QString::from("name"),
                QVariant::from(&QString::from(shown.name.as_str())),
            );
            network.insert(QString::from("signal"), QVariant::from(&shown.signal));
            network.insert(
                QString::from("standing"),
                QVariant::from(&shown.standing.repr),
            );
            network.insert(QString::from("known"), QVariant::from(&shown.known));
            network.insert(QString::from("secured"), QVariant::from(&shown.secured));
            networks.append(QVariant::from(&network));
        }
        networks
    }

    pub(crate) fn network_search(&self) -> ffi::NetworkSearch {
        self.network_view().search
    }

    pub(crate) fn joined_network(&self) -> QString {
        QString::from(self.network_view().joined.as_str())
    }

    pub(crate) fn looks_for_name(&self) -> bool {
        self.network_view().looks_for_name
    }

    pub(crate) fn join_error(&self) -> ffi::JoinError {
        self.network_view().join_error
    }
}
