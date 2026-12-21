pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What the buttons do on this screen, bottom right; the primary action
// last. `hints` is a list of `{ button, label }`, `button` a HintBar.Button.
Row {
    id: root

    enum Button {
        Accept,
        Back
    }

    required property Metrics metrics
    required property int buttonLabels
    property var hints: []

    // The label printed on the button: accept is the south face button,
    // back the east one. Without known labels, those of the interaction
    // specification's hint column.
    function glyph(button) {
        const accept = button === HintBar.Accept;
        switch (buttonLabels) {
        case Shell.PlayStation:
            return accept ? "\u00d7" : "\u25cb";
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

            // A circle for one character, a rounded rectangle for more.
            Rectangle {
                width: Math.max(root.metrics.glyphSize, glyph.implicitWidth + root.metrics.space3)
                height: root.metrics.glyphSize
                radius: glyph.text.length > 1 ? root.metrics.radiusSmall : height / 2
                color: Tokens.textPrimary

                UiText {
                    id: glyph

                    anchors.centerIn: parent
                    metrics: root.metrics
                    textStyle: UiText.Label
                    bold: true
                    color: Tokens.bgBase
                    text: root.glyph(hint.modelData.button)
                }
            }

            UiText {
                height: root.metrics.glyphSize
                metrics: root.metrics
                textStyle: UiText.Label
                text: hint.modelData.label
            }
        }
    }
}
