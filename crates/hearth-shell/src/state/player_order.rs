//! The stage that puts the players in order: A on each controller in turn
//! gives it the next number (`docs/design/content.md`, "Change player order").

use super::{Controller, Effect, Place, Shell};

impl Shell {
    /// The controllers that take a place in the order: those that drive the
    /// interface.
    fn players_to_order(&self) -> impl Iterator<Item = &Controller> {
        self.controllers
            .as_slice()
            .iter()
            .filter(|controller| !self.ignores_controller(controller.id))
    }

    pub(super) fn can_order_players(&self) -> bool {
        self.players_to_order().count() > 1
    }

    /// How many numbers the new order gives; 0 while the stage is closed.
    pub fn order_len(&self) -> usize {
        if self.settings_screen.place() == Place::PlayerOrder {
            self.players_to_order().count()
        } else {
            0
        }
    }

    /// The controllers that took their number in the new order.
    pub fn new_order(&self) -> impl Iterator<Item = &Controller> {
        let controllers = self.controllers.as_slice();
        self.new_order
            .iter()
            .filter_map(|&id| controllers.iter().find(|controller| controller.id == id))
    }

    /// The controller that pressed A takes the next number.
    pub(super) fn assign_player(&mut self) -> Vec<Effect> {
        if let Some(id) = self.pressed_by
            && !self.new_order.contains(&id)
        {
            self.new_order.push(id);
        }
        Vec::new()
    }

    /// The order applies once every controller has its number, and the stage
    /// closes. It closes too when there is no order to choose any more.
    pub(super) fn follow_player_order(&mut self) -> Vec<Effect> {
        if self.settings_screen.place() != Place::PlayerOrder || !self.settings_open() {
            self.new_order.clear();
            return Vec::new();
        }
        let players: Vec<_> = self.players_to_order().map(|player| player.id).collect();
        self.new_order.retain(|id| players.contains(id));
        let decided = self.new_order.len() == players.len();
        if players.len() < 2 || decided {
            self.settings_screen.place = Place::Rows;
            // Of the players, only the one who pressed last expects it to close.
            self.swallow_settings_accept();
        }
        if players.len() < 2 || !decided {
            return Vec::new();
        }
        vec![Effect::SetPlayerOrder(std::mem::take(&mut self.new_order))]
    }
}
