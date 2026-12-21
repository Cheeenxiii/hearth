pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What the buttons do on this screen, bottom right; the primary action
// last. `hints` is a list of `{ button, label }`, `button` a HintBar.Button.
// Until the button glyphs are vendored, a button is named in text.
Row {
    id: root

    enum Button {
        Accept,
        Back
    }

    required property Metrics metrics
    required property int buttonLabels
    property var hints: []

    // The name printed on the button: accept is the south face button, back
    // the east one. Without known labels, those of the interaction
    // specification's hint column.
    function buttonName(button) {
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

    anchors.right: parent.right
    anchors.bottom: parent.bottom
    anchors.rightMargin: metrics.marginX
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
                bold: true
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
