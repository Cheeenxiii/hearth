pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What the buttons do on this screen, at the bottom margin; the caller
// places it across. The primary action last. `hints` is a list of
// `{ button, label }`, `button` a HintBar.Button.
Row {
    id: root

    enum Button {
        Accept,
        Back,
        LeftRight,
        Menu,
        Action,
        Jump
    }

    required property Metrics metrics
    required property int buttonLabels
    property var hints: []

    // Accept is the south face button, back the east one, action the north
    // one, menu the one on the right of the middle, drawn as printed. On an
    // unknown controller, the face buttons are drawn by their positions, menu
    // by its three lines, and the triggers by the names the most controllers
    // print.
    function glyphs(button) {
        switch (button) {
        case HintBar.LeftRight:
            return ["xbox_dpad_horizontal_outline"];
        case HintBar.Accept:
            return [glyph("xbox_button_a", "playstation_button_cross", "xbox_button_b", "switch_buttons_down_outline")];
        case HintBar.Back:
            return [glyph("xbox_button_b", "playstation_button_circle", "xbox_button_a", "switch_buttons_right_outline")];
        case HintBar.Action:
            return [glyph("xbox_button_y", "playstation_button_triangle", "xbox_button_x", "switch_buttons_up_outline")];
        case HintBar.Menu:
            return [glyph("xbox_button_menu", "playstation5_button_options", "switch_button_plus", "xbox_button_menu")];
        case HintBar.Jump:
            return [glyph("xbox_lt", "playstation_trigger_l2", "switch_button_zl", "playstation_trigger_l2"), glyph("xbox_rt", "playstation_trigger_r2", "switch_button_zr", "playstation_trigger_r2")];
        default:
            return [];
        }
    }

    function glyph(xbox, playStation, nintendo, unknown) {
        switch (buttonLabels) {
        case Shell.Xbox:
            return xbox;
        case Shell.PlayStation:
            return playStation;
        case Shell.Nintendo:
            return nintendo;
        default:
            return unknown;
        }
    }

    anchors.bottom: parent.bottom
    anchors.bottomMargin: metrics.marginBottom
    spacing: metrics.hintGap

    Repeater {
        model: root.hints

        delegate: Row {
            id: hint

            required property var modelData

            spacing: root.metrics.hintGlyphGap

            Repeater {
                model: root.glyphs(hint.modelData.button)

                delegate: ButtonGlyph {
                    required property string modelData

                    name: modelData
                    size: root.metrics.glyphSize
                    color: Tokens.textPrimary
                }
            }

            UiText {
                anchors.verticalCenter: parent.verticalCenter
                metrics: root.metrics
                textStyle: UiText.Label
                text: hint.modelData.label
            }
        }
    }
}
