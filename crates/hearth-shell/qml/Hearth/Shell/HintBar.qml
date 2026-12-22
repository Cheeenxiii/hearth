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
        Action,
        Menu
    }

    required property Metrics metrics
    required property int buttonLabels
    property var hints: []

    // Accept is the south face button, back the east one, action the north one
    // and menu the one on the right of the middle, drawn as printed. On an
    // unknown controller, the face buttons are drawn by their positions and
    // menu by its three lines.
    function glyph(button) {
        if (button === HintBar.LeftRight)
            return "xbox_dpad_horizontal_outline";
        if (button === HintBar.Action) {
            switch (buttonLabels) {
            case Shell.Xbox:
                return "xbox_button_y";
            case Shell.PlayStation:
                return "playstation_button_triangle";
            case Shell.Nintendo:
                return "xbox_button_x";
            default:
                return "switch_buttons_up_outline";
            }
        }
        if (button === HintBar.Menu) {
            switch (buttonLabels) {
            case Shell.PlayStation:
                return "playstation5_button_options";
            case Shell.Nintendo:
                return "switch_button_plus";
            default:
                return "xbox_button_menu";
            }
        }
        const accept = button === HintBar.Accept;
        switch (buttonLabels) {
        case Shell.Xbox:
            return accept ? "xbox_button_a" : "xbox_button_b";
        case Shell.PlayStation:
            return accept ? "playstation_button_cross" : "playstation_button_circle";
        case Shell.Nintendo:
            return accept ? "xbox_button_b" : "xbox_button_a";
        default:
            return accept ? "switch_buttons_down_outline" : "switch_buttons_right_outline";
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

            ButtonGlyph {
                name: root.glyph(hint.modelData.button)
                size: root.metrics.glyphSize
                color: Tokens.textPrimary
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
