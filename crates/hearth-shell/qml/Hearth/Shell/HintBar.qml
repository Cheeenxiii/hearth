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
        LeftRight
    }

    required property Metrics metrics
    required property int buttonLabels
    property var hints: []

    // The name printed on the button: accept is the south face button, back
    // the east one; the D-pad has the same name everywhere. Without known
    // labels, those of the interaction specification's hint column.
    function buttonName(button) {
        if (button === HintBar.LeftRight)
            //: The four direction buttons of a controller.
            return qsTr("D-pad");
        const accept = button === HintBar.Accept;
        switch (buttonLabels) {
        case Shell.PlayStation:
            if (accept)
                //: The button of a PlayStation controller with a cross on it.
                return qsTr("Cross");
            //: The button of a PlayStation controller with a circle on it.
            return qsTr("Circle");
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
