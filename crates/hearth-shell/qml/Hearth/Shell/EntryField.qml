import QtQuick
import Hearth.Design
import Hearth.Shell

// The field of text entry: one line that scrolls to keep the caret in
// sight. It holds no text of its own; a touch asks for the caret.
Rectangle {
    id: root

    required property Metrics metrics
    required property TextEntryView entry
    required property string title

    height: metrics.textFieldHeight
    radius: metrics.radiusMedium
    color: Tokens.bgRaised
    border.color: Tokens.strokeStrong
    border.width: Math.max(1, Math.round(metrics.focusFrameWidth / 2))

    transform: Nudge {
        id: nudge

        metrics: root.metrics
    }

    Connections {
        target: root.entry

        function onRefused() {
            nudge.play(Shell.InPlace);
        }

        function onCaretChanged() {
            line.placeCaret();
        }
    }

    TextInput {
        id: line

        // TextInput moves its own caret when the text changes.
        function placeCaret() {
            cursorPosition = Math.min(root.entry.caret, length);
        }

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: root.metrics.rowPadding
        anchors.rightMargin: root.metrics.rowPadding
        anchors.verticalCenter: parent.verticalCenter
        clip: true
        readOnly: true
        activeFocusOnPress: false
        color: Tokens.textPrimary
        font.family: Tokens.fontFamily
        font.weight: Tokens.fontWeight
        font.pixelSize: root.metrics.headingSize
        text: root.entry.text
        onTextChanged: placeCaret()
        Component.onCompleted: placeCaret()

        Accessible.name: root.title
        Accessible.passwordEdit: root.entry.password
    }

    // A still caret, beside the text rather than in it, so that the clip
    // never cuts it.
    Rectangle {
        x: line.x + line.cursorRectangle.x - width / 2
        y: line.y + line.cursorRectangle.y
        width: root.metrics.focusFrameWidth
        height: line.cursorRectangle.height
        radius: width / 2
        color: Tokens.accent
    }

    MultiPointTouchArea {
        anchors.fill: parent
        mouseEnabled: false
        onPressed: points => root.entry.placeCaret(line.positionAt(points[0].x - line.x, line.height / 2))
    }
}
