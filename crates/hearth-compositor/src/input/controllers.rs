//! The controllers that InputPlumber presents as gamepads, and their player
//! numbers (ADR 0023).
//!
//! The registry holds no I/O: it takes the changes the compositor learns of
//! (controllers connecting and going, games starting and ending, the
//! shell's requests) and answers with the deltas to tell the shell and the
//! writes of the player order to ask of InputPlumber.

use std::collections::HashMap;

use crate::input::ButtonLabels;

/// Identifies a controller from its connection until it goes. Counts the
/// connections since the compositor started and is never reused.
pub type ControllerId = u32;

/// How a controller is connected, as `hearth_controller_v1` names it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionType {
    #[default]
    Unknown,
    BuiltIn,
    Usb,
    Bluetooth,
    /// Of another device, on which the player of this console plays the game.
    Remote,
    /// Of the console of a player who joined the game.
    Guest,
}

impl ConnectionType {
    /// Whether the controller is held in front of another device. It then
    /// plays the game and leaves the console alone: what it may do besides is
    /// [`Event::RemoteHome`](crate::input::inputplumber::Event::RemoteHome).
    pub fn is_of_another_device(self) -> bool {
        matches!(self, Self::Remote | Self::Guest)
    }
}

/// What is known of a controller when it connects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerInfo {
    /// The object path of its InputPlumber composite device.
    pub path: String,
    pub name: String,
    pub connection: ConnectionType,
    pub labels: ButtonLabels,
    /// The sysfs path of the device its kernel driver is bound to; empty
    /// when unknown.
    pub syspath: String,
}

/// A change to tell the shell, or a write to ask of InputPlumber. The
/// changes that make one group end with [`Delta::Done`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    Added(ControllerId),
    Removed(ControllerId),
    Player {
        id: ControllerId,
        number: u32,
    },
    /// The controller whose input reached the shell last.
    Active(ControllerId),
    Done,
    /// Have InputPlumber create the virtual gamepads of these composite
    /// devices in this order.
    WriteOrder(Vec<String>),
}

/// Why a write of the order waits for the end of the raw input stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Write {
    /// A controller connected or the last game went: not worth a write if a
    /// game has connected since.
    Membership,
    /// The shell asked for an order, or a running game numbers its gamepads anew.
    Needed,
}

#[derive(Debug, Default)]
pub struct Registry {
    next_id: ControllerId,
    controllers: HashMap<ControllerId, ControllerInfo>,
    /// The controller of player `n` is `slots[n - 1]`. A slot is empty only
    /// while a game is connected, after a controller left.
    slots: Vec<Option<ControllerId>>,
    /// The order the player chose last has a built-in controller before one
    /// that is not. Otherwise the built-in ones are the last players
    /// whenever no game is connected.
    built_in_first: bool,
    /// While InputPlumber comes back, the devices of the controllers it took with it, in
    /// player order: they return to these places.
    places: Vec<String>,
    /// InputPlumber takes every controller with it: those that go next come back.
    leaving: bool,
    games: usize,
    streaming: bool,
    deferred: Option<Write>,
    active: Option<ControllerId>,
}

impl Registry {
    /// InputPlumber is about to take every controller with it, and to bring
    /// them back. If it had not brought them all back since the last time, the
    /// places of then hold.
    pub fn interrupted(&mut self) {
        self.leaving = !self.controllers.is_empty();
        for (id, _) in self.listing().collect::<Vec<_>>() {
            let device = &self.controllers[&id].syspath;
            if !device.is_empty() && !self.places.contains(device) {
                self.places.push(device.clone());
            }
        }
    }

    /// InputPlumber had the time to bring every controller back: one that
    /// connects from now on is new.
    pub fn interruption_over(&mut self) {
        self.places.clear();
    }

    /// Takes the controllers that went and those that connected, in this
    /// order. A new controller takes the lowest free number, and one that
    /// InputPlumber brings back its place among the others.
    ///
    /// Until InputPlumber has brought them all back, the order is written at
    /// each connection during a game too: the game has just lost every virtual
    /// gamepad, and numbers them in the order in which InputPlumber creates
    /// them.
    ///
    /// A controller of the device to which the player took the game plays in
    /// their place, as player 1, also in a game that is under way, and gives the
    /// place back when it goes: the game numbers its players anew both times.
    pub fn update(&mut self, removed: &[String], added: Vec<ControllerInfo>) -> Vec<Delta> {
        let before = self.numbers();
        let mut deltas = Vec::new();
        let mut taken_along = false;
        for path in removed {
            if let Some(id) = self.id_of(path) {
                if !self.leaving {
                    taken_along |= self.connection(id) == ConnectionType::Remote;
                    let device = &self.controllers[&id].syspath;
                    self.places.retain(|other| other != device);
                }
                self.remove(id);
                deltas.push(Delta::Removed(id));
            }
        }
        if self.controllers.is_empty() {
            self.leaving = false;
        }
        let mut connected = false;
        let coming_back = !self.places.is_empty();
        if coming_back && !added.is_empty() {
            self.slots.retain(Option::is_some);
        }
        for info in added {
            if self.id_of(&info.path).is_none() {
                taken_along |= info.connection == ConnectionType::Remote;
                deltas.push(Delta::Added(self.add(info)));
                connected = true;
            }
        }
        if self.all_back() {
            self.places.clear();
        }
        if self.games == 0 || taken_along {
            self.close_up();
        } else {
            self.trim();
        }
        if deltas.is_empty() {
            return deltas;
        }
        deltas.extend(self.player_changes(&before));
        deltas.push(Delta::Done);
        let reason = if self.games == 0 {
            connected.then_some(Write::Membership)
        } else {
            (taken_along || coming_back && connected).then_some(Write::Needed)
        };
        // One that connects alone is player 1 whatever is written.
        let least = if connected { 2 } else { 1 };
        if let Some(reason) = reason
            && self.controllers.len() >= least
        {
            deltas.extend(self.write(reason));
        }
        deltas
    }

    /// Gives the listed controllers the numbers from 1 in that order, the
    /// others following in their present order. Ids that name no controller
    /// and repeated ids are ignored.
    pub fn set_order(&mut self, ids: &[ControllerId]) -> Vec<Delta> {
        let before = self.numbers();
        self.places.clear();
        let mut order: Vec<ControllerId> = Vec::new();
        for &id in ids {
            if self.controllers.contains_key(&id) && !order.contains(&id) {
                order.push(id);
            }
        }
        let built_in: Vec<bool> = order
            .iter()
            .filter(|&&id| !self.connection(id).is_of_another_device())
            .map(|&id| self.connection(id) == ConnectionType::BuiltIn)
            .collect();
        if built_in.contains(&true) && built_in.contains(&false) {
            self.built_in_first = !built_in.is_sorted();
        }
        for id in self.slots.iter().flatten() {
            if !order.contains(id) {
                order.push(*id);
            }
        }
        self.slots = order.into_iter().map(Some).collect();
        if self.games == 0 {
            self.close_up();
        }
        let mut deltas = self.player_changes(&before);
        deltas.push(Delta::Done);
        deltas.extend(self.write(Write::Needed));
        deltas
    }

    /// The number of games connected changed. When the last game goes, the
    /// numbers are closed up and the order is written again.
    pub fn games_changed(&mut self, games: usize) -> Vec<Delta> {
        let last_went = self.games > 0 && games == 0;
        self.games = games;
        if games > 0 {
            if self.deferred == Some(Write::Membership) {
                self.deferred = None;
            }
            return Vec::new();
        }
        if !last_went {
            return Vec::new();
        }
        let before = self.numbers();
        self.close_up();
        let mut deltas = self.player_changes(&before);
        if !deltas.is_empty() {
            deltas.push(Delta::Done);
        }
        if self.controllers.len() >= 2 {
            deltas.extend(self.write(Write::Membership));
        }
        deltas
    }

    /// A raw input stream began: writes of the order wait for its end,
    /// since a write re-creates the debug target the stream reads.
    pub fn stream_started(&mut self) {
        self.streaming = true;
    }

    /// The raw input stream ended; a write that waited for it follows,
    /// unless it was a membership write and fewer than two controllers
    /// remain.
    pub fn stream_ended(&mut self) -> Vec<Delta> {
        self.streaming = false;
        match self.deferred.take() {
            Some(Write::Membership) if self.controllers.len() < 2 => None,
            Some(_) => Some(Delta::WriteOrder(self.order())),
            None => None,
        }
        .into_iter()
        .collect()
    }

    /// The input of the controller at `path` reached the shell.
    pub fn activate(&mut self, path: &str) -> Option<Delta> {
        let id = self.id_of(path)?;
        if self.active == Some(id) {
            return None;
        }
        self.active = Some(id);
        Some(Delta::Active(id))
    }

    /// The controller whose input reached the shell last, if it is still
    /// connected.
    pub fn active(&self) -> Option<ControllerId> {
        self.active
    }

    /// The labels to expect of the next input while no connected controller
    /// has reached the shell: those of the first that can.
    pub fn expected_labels(&self) -> Option<ButtonLabels> {
        if self.active.is_some() {
            return None;
        }
        self.listing()
            .map(|(id, _)| &self.controllers[&id])
            .find(|info| !info.connection.is_of_another_device())
            .map(|info| info.labels)
    }

    pub fn info(&self, id: ControllerId) -> Option<&ControllerInfo> {
        self.controllers.get(&id)
    }

    pub fn id_of(&self, path: &str) -> Option<ControllerId> {
        self.controllers
            .iter()
            .find(|(_, info)| info.path == path)
            .map(|(&id, _)| id)
    }

    /// The controllers in player order, with their numbers.
    pub fn listing(&self) -> impl Iterator<Item = (ControllerId, u32)> {
        self.slots
            .iter()
            .zip(1..)
            .filter_map(|(slot, number)| slot.map(|id| (id, number)))
    }

    fn numbers(&self) -> HashMap<ControllerId, u32> {
        self.listing().collect()
    }

    /// The composite device paths in player order.
    fn order(&self) -> Vec<String> {
        self.slots
            .iter()
            .flatten()
            .map(|id| self.controllers[id].path.clone())
            .collect()
    }

    fn player_changes(&self, before: &HashMap<ControllerId, u32>) -> Vec<Delta> {
        self.listing()
            .filter(|(id, number)| before.get(id) != Some(number))
            .map(|(id, number)| Delta::Player { id, number })
            .collect()
    }

    fn add(&mut self, info: ControllerInfo) -> ControllerId {
        let id = self.next_id;
        self.next_id += 1;
        let place = self.place_of(&info.syspath);
        self.controllers.insert(id, info);
        if let Some(index) = place {
            self.slots.insert(index, Some(id));
        } else if let Some(hole) = self.slots.iter_mut().find(|slot| slot.is_none()) {
            *hole = Some(id);
        } else {
            self.slots.push(Some(id));
        }
        id
    }

    /// The slot that `device` takes from the first controller whose place is
    /// after its own, or else the next one, if InputPlumber brings it back.
    fn place_of(&self, device: &str) -> Option<usize> {
        let place = |device: &str| self.places.iter().position(|other| other == device);
        let own = place(device)?;
        let next = self.slots.iter().position(|slot| {
            slot.is_some_and(|id| {
                place(&self.controllers[&id].syspath).is_none_or(|other| other > own)
            })
        });
        Some(next.unwrap_or(self.slots.len()))
    }

    /// Whether InputPlumber has brought back every controller it took.
    fn all_back(&self) -> bool {
        self.places.iter().all(|device| {
            self.controllers
                .values()
                .any(|info| info.syspath == *device)
        })
    }

    fn connection(&self, id: ControllerId) -> ConnectionType {
        self.controllers[&id].connection
    }

    fn remove(&mut self, id: ControllerId) {
        self.controllers.remove(&id);
        for slot in &mut self.slots {
            if *slot == Some(id) {
                *slot = None;
            }
        }
        if self.active == Some(id) {
            self.active = None;
        }
    }

    /// Drops the empty slots, and puts the built-in controllers last unless
    /// the player chose otherwise: they are there from boot, and whoever
    /// connects another controller to a handheld means to play with it. Before
    /// everyone is the player who took the game along, and after everyone the
    /// guests. The order is otherwise kept.
    fn close_up(&mut self) {
        self.slots.retain(Option::is_some);
        let mut slots = std::mem::take(&mut self.slots);
        slots.sort_by_key(|slot| match slot.map(|id| self.connection(id)) {
            Some(ConnectionType::Remote) => 0,
            Some(ConnectionType::BuiltIn) if !self.built_in_first => 2,
            Some(ConnectionType::Guest) => 3,
            _ => 1,
        });
        self.slots = slots;
    }

    /// Drops the empty slots after the last controller, which are no holes.
    fn trim(&mut self) {
        while self.slots.last() == Some(&None) {
            self.slots.pop();
        }
    }

    /// A write of the order now, or once the raw input stream ends.
    fn write(&mut self, reason: Write) -> Option<Delta> {
        if self.streaming {
            self.deferred = self.deferred.max(Some(reason));
            None
        } else {
            Some(Delta::WriteOrder(self.order()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(path: &str) -> ControllerInfo {
        ControllerInfo {
            path: path.to_owned(),
            name: format!("Pad {path}"),
            connection: ConnectionType::Usb,
            labels: ButtonLabels::Position,
            syspath: String::new(),
        }
    }

    fn paths(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    }

    fn connect(registry: &mut Registry, names: &[&str]) -> Vec<Delta> {
        registry.update(&[], names.iter().map(|&name| info(name)).collect())
    }

    fn connect_built_in(registry: &mut Registry, name: &str) -> Vec<Delta> {
        connect_by(registry, name, ConnectionType::BuiltIn)
    }

    fn connect_by(registry: &mut Registry, name: &str, connection: ConnectionType) -> Vec<Delta> {
        let controller = ControllerInfo {
            connection,
            ..info(name)
        };
        registry.update(&[], vec![controller])
    }

    fn disconnect(registry: &mut Registry, names: &[&str]) -> Vec<Delta> {
        registry.update(&paths(names), Vec::new())
    }

    fn numbers(registry: &Registry) -> Vec<(ControllerId, u32)> {
        registry.listing().collect()
    }

    fn write(names: &[&str]) -> Delta {
        Delta::WriteOrder(paths(names))
    }

    fn player(id: ControllerId, number: u32) -> Delta {
        Delta::Player { id, number }
    }

    #[test]
    fn a_controller_takes_the_next_number() {
        let mut registry = Registry::default();
        assert_eq!(
            connect(&mut registry, &["a"]),
            [Delta::Added(0), player(0, 1), Delta::Done]
        );
        assert_eq!(
            connect(&mut registry, &["b"]),
            [
                Delta::Added(1),
                player(1, 2),
                Delta::Done,
                write(&["a", "b"])
            ]
        );
    }

    #[test]
    fn controllers_connecting_together_are_one_change_and_one_write() {
        let mut registry = Registry::default();
        assert_eq!(
            connect(&mut registry, &["a", "b", "c"]),
            [
                Delta::Added(0),
                Delta::Added(1),
                Delta::Added(2),
                player(0, 1),
                player(1, 2),
                player(2, 3),
                Delta::Done,
                write(&["a", "b", "c"])
            ]
        );
    }

    #[test]
    fn a_connected_controller_goes_before_the_built_in_one() {
        let mut registry = Registry::default();
        connect_built_in(&mut registry, "deck");
        assert_eq!(
            connect(&mut registry, &["a"]),
            [
                Delta::Added(1),
                player(1, 1),
                player(0, 2),
                Delta::Done,
                write(&["a", "deck"])
            ]
        );
        connect(&mut registry, &["b"]);
        assert_eq!(numbers(&registry), [(1, 1), (2, 2), (0, 3)]);
        disconnect(&mut registry, &["a", "b"]);
        assert_eq!(numbers(&registry), [(0, 1)]);
    }

    #[test]
    fn a_built_in_controller_found_last_stays_last() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a"]);
        connect_built_in(&mut registry, "deck");
        assert_eq!(numbers(&registry), [(0, 1), (1, 2)]);
    }

    #[test]
    fn controllers_that_joined_a_game_go_before_the_built_in_one_after_it() {
        let mut registry = Registry::default();
        connect_built_in(&mut registry, "deck");
        registry.games_changed(1);
        connect(&mut registry, &["a"]);
        connect(&mut registry, &["b"]);
        assert_eq!(numbers(&registry), [(0, 1), (1, 2), (2, 3)]);
        assert_eq!(
            registry.games_changed(0),
            [
                player(1, 1),
                player(2, 2),
                player(0, 3),
                Delta::Done,
                write(&["a", "b", "deck"])
            ]
        );
    }

    #[test]
    fn whoever_took_the_game_along_comes_first_and_guests_last() {
        let mut registry = Registry::default();
        connect_by(&mut registry, "guest", ConnectionType::Guest);
        connect_built_in(&mut registry, "deck");
        connect(&mut registry, &["a"]);
        connect_by(&mut registry, "phone", ConnectionType::Remote);
        assert_eq!(numbers(&registry), [(3, 1), (2, 2), (1, 3), (0, 4)]);

        // Where those are in an order says nothing of the built-in one.
        registry.set_order(&[1, 0, 3]);
        disconnect(&mut registry, &["phone"]);
        connect(&mut registry, &["b"]);
        assert_eq!(numbers(&registry), [(2, 1), (4, 2), (1, 3), (0, 4)]);
    }

    #[test]
    fn a_game_taken_along_has_its_player_first_until_they_are_back() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a"]);
        registry.games_changed(1);
        assert_eq!(
            connect_by(&mut registry, "phone", ConnectionType::Remote),
            [
                Delta::Added(1),
                player(1, 1),
                player(0, 2),
                Delta::Done,
                write(&["phone", "a"])
            ]
        );
        assert_eq!(
            disconnect(&mut registry, &["phone"]),
            [Delta::Removed(1), player(0, 1), Delta::Done, write(&["a"])]
        );
    }

    #[test]
    fn a_guest_that_joins_or_leaves_a_game_renumbers_nobody() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a"]);
        registry.games_changed(1);
        assert_eq!(
            connect_by(&mut registry, "guest", ConnectionType::Guest),
            [Delta::Added(1), player(1, 2), Delta::Done]
        );
        assert_eq!(
            disconnect(&mut registry, &["guest"]),
            [Delta::Removed(1), Delta::Done]
        );
    }

    #[test]
    fn the_hints_are_for_a_controller_that_reaches_the_shell() {
        let mut registry = Registry::default();
        connect_by(&mut registry, "phone", ConnectionType::Remote);
        assert_eq!(registry.expected_labels(), None);
        let deck = ControllerInfo {
            labels: ButtonLabels::Xbox,
            connection: ConnectionType::BuiltIn,
            ..info("deck")
        };
        registry.update(&[], vec![deck]);
        assert_eq!(numbers(&registry), [(0, 1), (1, 2)]);
        assert_eq!(registry.expected_labels(), Some(ButtonLabels::Xbox));
    }

    #[test]
    fn a_controller_that_took_a_hole_in_a_game_keeps_its_number_after_it() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b"]);
        connect_built_in(&mut registry, "deck");
        registry.games_changed(1);
        disconnect(&mut registry, &["a"]);
        connect(&mut registry, &["a"]);
        registry.games_changed(0);
        assert_eq!(numbers(&registry), [(3, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn an_order_with_the_built_in_controller_first_outlives_reconnections() {
        let mut registry = Registry::default();
        connect_built_in(&mut registry, "deck");
        connect(&mut registry, &["a"]);
        registry.set_order(&[0, 1]);
        disconnect(&mut registry, &["a"]);
        connect(&mut registry, &["a", "b"]);
        assert_eq!(numbers(&registry), [(0, 1), (2, 2), (3, 3)]);
    }

    #[test]
    fn an_order_with_the_built_in_controller_last_keeps_it_last() {
        let mut registry = Registry::default();
        connect_built_in(&mut registry, "deck");
        connect(&mut registry, &["a"]);
        registry.set_order(&[0, 1]);
        registry.set_order(&[1, 0]);
        connect(&mut registry, &["b"]);
        assert_eq!(numbers(&registry), [(1, 1), (2, 2), (0, 3)]);
    }

    #[test]
    fn a_controller_missing_from_an_order_goes_before_the_built_in_one() {
        let mut registry = Registry::default();
        connect_built_in(&mut registry, "deck");
        connect(&mut registry, &["a", "b"]);
        registry.set_order(&[1, 0]);
        assert_eq!(numbers(&registry), [(1, 1), (2, 2), (0, 3)]);
        disconnect(&mut registry, &["a", "b"]);
        connect(&mut registry, &["c"]);
        assert_eq!(numbers(&registry), [(3, 1), (0, 2)]);
    }

    #[test]
    fn an_order_of_built_in_controllers_only_keeps_the_choice_made_before() {
        let mut registry = Registry::default();
        connect_built_in(&mut registry, "left");
        connect_built_in(&mut registry, "right");
        connect(&mut registry, &["a"]);
        registry.set_order(&[0, 1, 2]);
        disconnect(&mut registry, &["a"]);
        registry.set_order(&[1, 0]);
        connect(&mut registry, &["a"]);
        assert_eq!(numbers(&registry), [(1, 1), (0, 2), (3, 3)]);
    }

    #[test]
    fn an_order_chosen_during_a_game_stays_after_it() {
        let mut registry = Registry::default();
        connect_built_in(&mut registry, "deck");
        registry.games_changed(1);
        connect(&mut registry, &["a"]);
        registry.set_order(&[0, 1]);
        registry.games_changed(0);
        assert_eq!(numbers(&registry), [(0, 1), (1, 2)]);
    }

    #[test]
    fn a_removal_closes_up_the_numbers_while_no_game_is_connected() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b", "c"]);
        assert_eq!(
            disconnect(&mut registry, &["a"]),
            [Delta::Removed(0), player(1, 1), player(2, 2), Delta::Done]
        );
        assert_eq!(numbers(&registry), [(1, 1), (2, 2)]);
    }

    #[test]
    fn a_removal_leaves_a_hole_while_a_game_is_connected() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b", "c"]);
        registry.games_changed(1);
        assert_eq!(
            disconnect(&mut registry, &["a"]),
            [Delta::Removed(0), Delta::Done]
        );
        assert_eq!(numbers(&registry), [(1, 2), (2, 3)]);
    }

    #[test]
    fn the_last_controller_going_leaves_no_hole() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b"]);
        registry.games_changed(1);
        disconnect(&mut registry, &["b"]);
        assert_eq!(connect(&mut registry, &["c"])[1], player(2, 2));
    }

    #[test]
    fn a_new_controller_fills_the_lowest_hole_without_a_write() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b", "c"]);
        registry.games_changed(1);
        disconnect(&mut registry, &["a", "c"]);
        assert_eq!(
            connect(&mut registry, &["d"]),
            [Delta::Added(3), player(3, 1), Delta::Done]
        );
        assert_eq!(numbers(&registry), [(3, 1), (1, 2)]);
    }

    #[test]
    fn the_numbers_close_up_and_the_order_is_written_when_the_last_game_goes() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b", "c"]);
        registry.games_changed(2);
        disconnect(&mut registry, &["a"]);
        assert_eq!(registry.games_changed(1), []);
        assert_eq!(
            registry.games_changed(0),
            [player(1, 1), player(2, 2), Delta::Done, write(&["b", "c"])]
        );
    }

    #[test]
    fn the_last_game_going_writes_the_order_even_when_nothing_closes_up() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b"]);
        registry.games_changed(1);
        assert_eq!(registry.games_changed(0), [write(&["a", "b"])]);
    }

    #[test]
    fn one_controller_needs_no_write() {
        let mut registry = Registry::default();
        assert!(!connect(&mut registry, &["a"]).contains(&write(&["a"])));
        registry.games_changed(1);
        assert_eq!(registry.games_changed(0), []);
    }

    #[test]
    fn no_write_while_a_game_is_connected_but_a_requested_one() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a"]);
        registry.games_changed(1);
        assert_eq!(
            connect(&mut registry, &["b"]),
            [Delta::Added(1), player(1, 2), Delta::Done]
        );
        assert_eq!(
            registry.set_order(&[1, 0]),
            [player(1, 1), player(0, 2), Delta::Done, write(&["b", "a"])]
        );
    }

    /// Controllers with a device each, which outlives InputPlumber.
    fn plug(registry: &mut Registry, names: &[(&str, &str)]) -> Vec<Delta> {
        let added = names
            .iter()
            .map(|&(path, device)| ControllerInfo {
                syspath: device.to_owned(),
                ..info(path)
            })
            .collect();
        registry.update(&[], added)
    }

    fn interrupt(registry: &mut Registry, paths: &[&str]) {
        registry.interrupted();
        disconnect(registry, paths);
    }

    #[test]
    fn players_keep_their_places_when_inputplumber_comes_back_during_a_game() {
        let mut registry = Registry::default();
        plug(
            &mut registry,
            &[("0", "red"), ("1", "blue"), ("2", "green")],
        );
        registry.games_changed(1);
        interrupt(&mut registry, &["0", "1", "2"]);

        assert_eq!(
            plug(&mut registry, &[("0", "blue")]),
            [Delta::Added(3), player(3, 1), Delta::Done]
        );
        assert_eq!(
            plug(&mut registry, &[("1", "red")]),
            [
                Delta::Added(4),
                player(4, 1),
                player(3, 2),
                Delta::Done,
                write(&["1", "0"])
            ]
        );
        assert_eq!(
            plug(&mut registry, &[("2", "green")]),
            [
                Delta::Added(5),
                player(5, 3),
                Delta::Done,
                write(&["1", "0", "2"])
            ],
            "its virtual gamepad may be there before those that the last write creates again"
        );
        assert_eq!(
            plug(&mut registry, &[("3", "new")]),
            [Delta::Added(6), player(6, 4), Delta::Done],
            "all are back"
        );
    }

    #[test]
    fn a_controller_unplugged_after_it_came_back_is_a_new_one() {
        let mut registry = Registry::default();
        plug(
            &mut registry,
            &[("0", "red"), ("1", "blue"), ("2", "green")],
        );
        registry.games_changed(1);
        interrupt(&mut registry, &["0", "1", "2"]);
        plug(&mut registry, &[("0", "red"), ("1", "blue")]);
        disconnect(&mut registry, &["0"]);
        plug(&mut registry, &[("2", "green"), ("0", "red")]);
        assert_eq!(numbers(&registry), [(4, 1), (5, 2), (6, 3)]);
    }

    #[test]
    fn a_new_controller_goes_after_those_inputplumber_brings_back() {
        let mut registry = Registry::default();
        plug(&mut registry, &[("0", "red")]);
        registry.games_changed(1);
        interrupt(&mut registry, &["0"]);
        plug(&mut registry, &[("0", "new"), ("1", "red")]);
        assert_eq!(numbers(&registry), [(2, 1), (1, 2)]);
    }

    #[test]
    fn a_second_interruption_keeps_the_places_of_the_first() {
        let mut registry = Registry::default();
        plug(&mut registry, &[("0", "red"), ("1", "blue")]);
        registry.games_changed(1);
        interrupt(&mut registry, &["0", "1"]);
        plug(&mut registry, &[("0", "blue")]);
        interrupt(&mut registry, &["0"]);
        plug(&mut registry, &[("0", "blue"), ("1", "red")]);
        assert_eq!(numbers(&registry), [(4, 1), (3, 2)]);
    }

    #[test]
    fn places_are_forgotten_once_the_interruption_is_over_or_the_player_chose() {
        let mut registry = Registry::default();
        plug(&mut registry, &[("0", "red"), ("1", "blue")]);
        registry.games_changed(1);
        interrupt(&mut registry, &["0", "1"]);
        plug(&mut registry, &[("0", "blue")]);
        registry.interruption_over();
        plug(&mut registry, &[("1", "red")]);
        assert_eq!(numbers(&registry), [(2, 1), (3, 2)]);

        interrupt(&mut registry, &["0", "1"]);
        plug(&mut registry, &[("0", "red")]);
        registry.set_order(&[4]);
        plug(&mut registry, &[("1", "blue")]);
        assert_eq!(numbers(&registry), [(4, 1), (5, 2)]);
    }

    #[test]
    fn ids_are_never_reused() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a"]);
        disconnect(&mut registry, &["a"]);
        assert_eq!(connect(&mut registry, &["a"])[0], Delta::Added(1));
    }

    #[test]
    fn a_path_already_connected_is_not_connected_again() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a"]);
        assert_eq!(connect(&mut registry, &["a"]), []);
        assert_eq!(disconnect(&mut registry, &["unknown"]), []);
    }

    #[test]
    fn the_listed_controllers_come_first_in_the_order_given() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b", "c"]);
        assert_eq!(
            registry.set_order(&[2, 1]),
            [
                player(2, 1),
                player(0, 3),
                Delta::Done,
                write(&["c", "b", "a"])
            ]
        );
    }

    #[test]
    fn unknown_and_repeated_ids_are_ignored() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b", "c"]);
        assert_eq!(
            registry.set_order(&[9, 1, 1, 7, 1]),
            [
                player(1, 1),
                player(0, 2),
                Delta::Done,
                write(&["b", "a", "c"])
            ]
        );
    }

    #[test]
    fn an_order_that_changes_nothing_still_answers_and_writes() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b"]);
        assert_eq!(registry.set_order(&[]), [Delta::Done, write(&["a", "b"])]);
    }

    #[test]
    fn an_order_closes_up_the_holes() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b", "c"]);
        registry.games_changed(1);
        disconnect(&mut registry, &["a"]);
        assert_eq!(
            registry.set_order(&[2]),
            [player(2, 1), Delta::Done, write(&["c", "b"])]
        );
    }

    #[test]
    fn writes_wait_for_the_end_of_the_stream() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a"]);
        registry.stream_started();
        let deltas = connect(&mut registry, &["b"]);
        assert_eq!(deltas.last(), Some(&Delta::Done));
        assert_eq!(registry.set_order(&[1]).last(), Some(&Delta::Done));
        assert_eq!(registry.stream_ended(), [write(&["b", "a"])]);
        assert_eq!(registry.stream_ended(), []);
    }

    #[test]
    fn a_write_that_waited_for_the_stream_is_dropped_if_a_game_connected() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a"]);
        registry.stream_started();
        connect(&mut registry, &["b"]);
        registry.games_changed(1);
        assert_eq!(registry.stream_ended(), []);
    }

    #[test]
    fn a_membership_write_that_waited_for_the_stream_is_dropped_below_two_controllers() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a"]);
        registry.stream_started();
        connect(&mut registry, &["b"]);
        disconnect(&mut registry, &["a"]);
        assert_eq!(registry.stream_ended(), []);
    }

    #[test]
    fn a_requested_write_that_waited_for_the_stream_survives_a_game() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b"]);
        registry.stream_started();
        registry.set_order(&[1]);
        registry.games_changed(1);
        assert_eq!(registry.stream_ended(), [write(&["b", "a"])]);
    }

    #[test]
    fn the_active_controller_changes_only_when_another_one_is_used() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b"]);
        assert_eq!(registry.active(), None);
        assert_eq!(registry.activate("a"), Some(Delta::Active(0)));
        assert_eq!(registry.activate("a"), None);
        assert_eq!(registry.activate("b"), Some(Delta::Active(1)));
        assert_eq!(registry.activate("unknown"), None);
        assert_eq!(registry.active(), Some(1));
    }

    #[test]
    fn the_labels_of_player_1_are_expected_until_a_controller_is_used() {
        let mut registry = Registry::default();
        assert_eq!(registry.expected_labels(), None);
        let labelled = |path, labels| ControllerInfo {
            labels,
            ..info(path)
        };
        registry.update(
            &[],
            vec![
                labelled("a", ButtonLabels::Nintendo),
                labelled("b", ButtonLabels::Xbox),
            ],
        );
        assert_eq!(registry.expected_labels(), Some(ButtonLabels::Nintendo));
        registry.activate("a");
        assert_eq!(registry.expected_labels(), None);
        disconnect(&mut registry, &["a"]);
        assert_eq!(registry.expected_labels(), Some(ButtonLabels::Xbox));
    }

    #[test]
    fn a_removed_controller_is_no_longer_active() {
        let mut registry = Registry::default();
        connect(&mut registry, &["a", "b"]);
        registry.activate("a");
        disconnect(&mut registry, &["a"]);
        assert_eq!(registry.active(), None);
    }
}
