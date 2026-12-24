pragma Singleton

import QtQuick
import Hearth.Design

// The glyphs of the buttons of the player's controller, as printed on it. On
// an unknown controller the face buttons are drawn by their positions, and L1,
// R1, L2, R2, L3 and R3 name the others.
QtObject {
    // The glyph of a Controller.ControllerButton on a controller with these
    // Controller.ButtonLabels; empty for another value, and on a remote.
    function glyph(place, buttonLabels) {
        if (buttonLabels === Controller.Remote)
            return "";
        const pick = (ofXbox, ofNintendo, ofPlayStation, other) => {
            switch (buttonLabels) {
            case Controller.Xbox:
                return ofXbox;
            case Controller.Nintendo:
                return ofNintendo;
            case Controller.PlayStation:
                return ofPlayStation;
            default:
                return other ?? ofPlayStation;
            }
        };
        switch (place) {
        case Controller.BottomButton:
            return pick("xbox_button_a", "xbox_button_b", "playstation_button_cross", "switch_buttons_down_outline");
        case Controller.RightButton:
            return pick("xbox_button_b", "xbox_button_a", "playstation_button_circle", "switch_buttons_right_outline");
        case Controller.TopButton:
            return pick("xbox_button_y", "xbox_button_x", "playstation_button_triangle", "switch_buttons_up_outline");
        case Controller.LeftButton:
            return pick("xbox_button_x", "xbox_button_y", "playstation_button_square", "switch_buttons_left_outline");
        case Controller.L1Button:
            return pick("xbox_lb", "switch_button_l", "playstation_trigger_l1");
        case Controller.R1Button:
            return pick("xbox_rb", "switch_button_r", "playstation_trigger_r1");
        case Controller.L2Button:
            return pick("xbox_lt", "switch_button_zl", "playstation_trigger_l2");
        case Controller.R2Button:
            return pick("xbox_rt", "switch_button_zr", "playstation_trigger_r2");
        case Controller.L3Button:
            return pick("xbox_ls", "xbox_ls", "playstation_button_l3");
        case Controller.R3Button:
            return pick("xbox_rs", "xbox_rs", "playstation_button_r3");
        case Controller.SelectButton:
            return pick("xbox_button_view", "switch_button_minus", "playstation5_button_create", "xbox_button_view");
        case Controller.StartButton:
            return pick("xbox_button_menu", "switch_button_plus", "playstation5_button_options", "xbox_button_menu");
        case Controller.DpadUpButton:
            return "xbox_dpad_up_outline";
        case Controller.DpadDownButton:
            return "xbox_dpad_down_outline";
        case Controller.DpadLeftButton:
            return "xbox_dpad_left_outline";
        case Controller.DpadRightButton:
            return "xbox_dpad_right_outline";
        case Controller.HomeButton:
            return buttonLabels === Controller.Xbox ? "xbox_guide" : "switch_button_home";
        default:
            return "";
        }
    }
}
