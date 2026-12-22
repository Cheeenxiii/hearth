pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What the buttons do on this screen, at the bottom margin; the caller
// places it across. The primary action last. `hints` is a list of
// `{ button, label }`, `button` a HintBar.Button. Until the button glyphs
// are vendored, a button is named in text.
Row {
    id: root

    enum Button {
        Accept,
        Back,
        LeftRight,
        Action
    }

    required property Metrics metrics
    required property int buttonLabels
    property var hints: []

    // The name printed on the button: accept is the south face button, back
    // the east one, action the north one; the D-pad has the same name
    // everywhere. Without known labels, those of the interaction
    // specification's hint column.
    function buttonName(button) {
        if (button === HintBar.LeftRight)
            return qsTr("D-pad");
        if (button === HintBar.Action) {
            switch (buttonLabels) {
            case Shell.PlayStation:
                return qsTr("Triangle");
            case Shell.Nintendo:
                return "X";
            default:
                return "Y";
            }
        }
        const accept = button === HintBar.Accept;
        switch (buttonLabels) {
        case Shell.PlayStation:
            return accept ? qsTr("Cross") : qsTr("Circle");
        case Shell.Nintendo:
            return accept ? "B" : "A";
        default:
            return accept ? "A" : "B";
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

            UiText {
                metrics: root.metrics
                textStyle: UiText.Label
                color: Tokens.textSecondary
                text: root.buttonName(hint.modelData.button)
            }

            UiText {
                metrics: root.metrics
                textStyle: UiText.Label
                text: hint.modelData.label
            }
        }
    }
}
