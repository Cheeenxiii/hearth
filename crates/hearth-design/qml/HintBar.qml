pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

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
        Menu,
        Home
    }

    required property Metrics metrics
    required property int buttonLabels
    // Whether the right face button accepts and the bottom one goes back, as
    // on Nintendo's consoles.
    property bool confirmsRight: false
    property var hints: []
    // Whether a finger can tap the hint of back.
    property bool takesTouch: false

    signal backTapped(int finger)

    // Accept is the bottom face button and back the right one, unless
    // confirmsRight swaps them; action is the top one and menu the one on the
    // right of the middle.
    function glyph(button) {
        switch (button) {
        case HintBar.LeftRight:
            return "xbox_dpad_horizontal_outline";
        case HintBar.UpDown:
            return "xbox_dpad_vertical_outline";
        case HintBar.Back:
            return ControllerGlyphs.glyph(confirmsRight ? Controller.BottomButton : Controller.RightButton, buttonLabels);
        case HintBar.Action:
            return ControllerGlyphs.glyph(Controller.TopButton, buttonLabels);
        case HintBar.Menu:
            return ControllerGlyphs.glyph(Controller.StartButton, buttonLabels);
        case HintBar.Home:
            return ControllerGlyphs.glyph(Controller.HomeButton, buttonLabels);
        default:
            return ControllerGlyphs.glyph(confirmsRight ? Controller.RightButton : Controller.BottomButton, buttonLabels);
        }
    }

    anchors.bottom: parent.bottom
    anchors.bottomMargin: metrics.marginBottom
    spacing: metrics.hintGap

    Repeater {
        model: root.buttonLabels === Controller.Remote ? [] : root.hints

        delegate: Row {
            id: hint

            required property var modelData

            spacing: root.metrics.hintGlyphGap
            transform: Lift {
                target: hint
                focused: false
                touched: tap.pressed
            }

            Tap {
                id: tap

                metrics: root.metrics
                enabled: root.takesTouch && hint.modelData.button === HintBar.Back
                onTapped: point => root.backTapped(point.id)
            }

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
