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
        UpDown,
        Action,
        Menu
    }

    required property Metrics metrics
    required property int buttonLabels
    property var hints: []

    // Accept is the south face button, back the east one, action the north
    // one and menu the one on the right of the middle.
    function glyph(button) {
        switch (button) {
        case HintBar.LeftRight:
            return "xbox_dpad_horizontal_outline";
        case HintBar.UpDown:
            return "xbox_dpad_vertical_outline";
        case HintBar.Back:
            return ControllerGlyphs.glyph(Shell.RightButton, buttonLabels);
        case HintBar.Action:
            return ControllerGlyphs.glyph(Shell.TopButton, buttonLabels);
        case HintBar.Menu:
            return ControllerGlyphs.glyph(Shell.StartButton, buttonLabels);
        default:
            return ControllerGlyphs.glyph(Shell.BottomButton, buttonLabels);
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
