import Hearth.Design
import Hearth.Shell

// The controller button that presses a key of the on-screen keyboard; no
// name for a key without a button.
ButtonGlyph {
    required property int kind
    required property int buttonLabels

    name: {
        const playStation = buttonLabels === Shell.PlayStation;
        const nintendo = buttonLabels === Shell.Nintendo;
        const xbox = buttonLabels === Shell.Xbox;
        // L1, R1, L2 and R2 name the shoulders of an unknown controller.
        const family = (ofXbox, ofNintendo, other) => xbox ? ofXbox : nintendo ? ofNintendo : other;
        const face = (letter, shape, position) => playStation ? shape : xbox || nintendo ? letter : position;
        switch (kind) {
        case TextEntryView.BackspaceKey:
            return face("xbox_button_x", "playstation_button_square", "switch_buttons_left_outline");
        case TextEntryView.SpaceKey:
            return face("xbox_button_y", "playstation_button_triangle", "switch_buttons_up_outline");
        case TextEntryView.LeftKey:
            return family("xbox_lb", "switch_button_l", "playstation_trigger_l1");
        case TextEntryView.RightKey:
            return family("xbox_rb", "switch_button_r", "playstation_trigger_r1");
        case TextEntryView.ShiftKey:
            return family("xbox_lt", "switch_button_zl", "playstation_trigger_l2");
        case TextEntryView.PageKey:
            return family("xbox_rt", "switch_button_zr", "playstation_trigger_r2");
        case TextEntryView.DoneKey:
            return playStation ? "playstation5_button_options" : nintendo ? "switch_button_plus" : "xbox_button_menu";
        default:
            return "";
        }
    }
}
