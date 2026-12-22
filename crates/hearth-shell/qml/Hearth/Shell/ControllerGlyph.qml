import Hearth.Design
import Hearth.Shell

// A button of the controller, a HintBar.Button, drawn as printed. On an
// unknown controller, the face buttons are drawn by their positions, the
// shoulders by the names of theirs, and menu by its three lines.
ButtonGlyph {
    id: root

    required property int button
    required property int buttonLabels

    // Accept is the south face button and back the east one. Context and
    // action are the X and the Y that InputPlumber reports
    // (docs/design/interaction.md, "Button glyphs"), and menu is on the right
    // of the middle.
    name: {
        switch (button) {
        case HintBar.Accept:
            return printed("xbox_button_a", "xbox_button_b", "playstation_button_cross", "switch_buttons_down_outline");
        case HintBar.Back:
            return printed("xbox_button_b", "xbox_button_a", "playstation_button_circle", "switch_buttons_right_outline");
        case HintBar.Context:
            return printed("xbox_button_x", "xbox_button_x", "playstation_button_square", "switch_buttons_left_outline");
        case HintBar.Action:
            return printed("xbox_button_y", "xbox_button_y", "playstation_button_triangle", "switch_buttons_up_outline");
        case HintBar.Menu:
            return printed("xbox_button_menu", "switch_button_plus", "playstation5_button_options", "xbox_button_menu");
        case HintBar.LeftRight:
            return "xbox_dpad_horizontal_outline";
        case HintBar.L1:
            return printed("xbox_lb", "switch_button_l", "playstation_trigger_l1", "playstation_trigger_l1");
        case HintBar.R1:
            return printed("xbox_rb", "switch_button_r", "playstation_trigger_r1", "playstation_trigger_r1");
        case HintBar.L2:
            return printed("xbox_lt", "switch_button_zl", "playstation_trigger_l2", "playstation_trigger_l2");
        case HintBar.R2:
            return printed("xbox_rt", "switch_button_zr", "playstation_trigger_r2", "playstation_trigger_r2");
        default:
            return "";
        }
    }

    function printed(xbox, nintendo, playStation, unknown) {
        switch (root.buttonLabels) {
        case Shell.Xbox:
            return xbox;
        case Shell.Nintendo:
            return nintendo;
        case Shell.PlayStation:
            return playStation;
        default:
            return unknown;
        }
    }
}
