pragma Singleton

import QtQuick
import Hearth.Shell

// The glyphs of the buttons of the player's controller, as printed on it. On
// an unknown controller the face buttons are drawn by their positions, and L1,
// R1, L2, R2, L3 and R3 name the others.
QtObject {
    // The glyph of a Shell.ControllerButton on a controller with these
    // Shell.ButtonLabels; empty for another value.
    function glyph(place, buttonLabels) {
        const pick = (ofXbox, ofNintendo, ofPlayStation, other) => {
            switch (buttonLabels) {
            case Shell.Xbox:
                return ofXbox;
            case Shell.Nintendo:
                return ofNintendo;
            case Shell.PlayStation:
                return ofPlayStation;
            default:
                return other ?? ofPlayStation;
            }
        };
        switch (place) {
        case Shell.BottomButton:
            return pick("xbox_button_a", "xbox_button_b", "playstation_button_cross", "switch_buttons_down_outline");
        case Shell.RightButton:
            return pick("xbox_button_b", "xbox_button_a", "playstation_button_circle", "switch_buttons_right_outline");
        case Shell.TopButton:
            return pick("xbox_button_y", "xbox_button_x", "playstation_button_triangle", "switch_buttons_up_outline");
        case Shell.LeftButton:
            return pick("xbox_button_x", "xbox_button_y", "playstation_button_square", "switch_buttons_left_outline");
        case Shell.L1Button:
            return pick("xbox_lb", "switch_button_l", "playstation_trigger_l1");
        case Shell.R1Button:
            return pick("xbox_rb", "switch_button_r", "playstation_trigger_r1");
        case Shell.L2Button:
            return pick("xbox_lt", "switch_button_zl", "playstation_trigger_l2");
        case Shell.R2Button:
            return pick("xbox_rt", "switch_button_zr", "playstation_trigger_r2");
        case Shell.L3Button:
            return pick("xbox_ls", "xbox_ls", "playstation_button_l3");
        case Shell.R3Button:
            return pick("xbox_rs", "xbox_rs", "playstation_button_r3");
        case Shell.SelectButton:
            return pick("xbox_button_view", "switch_button_minus", "playstation5_button_create", "xbox_button_view");
        case Shell.StartButton:
            return pick("xbox_button_menu", "switch_button_plus", "playstation5_button_options", "xbox_button_menu");
        default:
            return "";
        }
    }
}
