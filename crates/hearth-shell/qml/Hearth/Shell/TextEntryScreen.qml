import QtQuick
import Hearth.Design
import Hearth.Shell

// T8 Text entry: asks for one line of text, with the on-screen keyboard.
// Specification: docs/design/keyboard.md.
Rectangle {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property TextEntryView entry
    // What is asked.
    required property string title
    // A line above the field.
    property string message: ""
    // Why an empty text cannot be given back; the least length says it
    // when this is empty.
    property string emptyText: ""

    color: Tokens.bgBase
    opacity: entry.open ? 1 : 0
    visible: opacity > 0

    Behavior on opacity {
        NumberAnimation {
            duration: Tokens.durationSlow
            easing.type: Tokens.easingMove
        }
    }

    StatusBar {
        metrics: root.metrics
        trailingHidden: root.shell.notices.length > 0

        UiText {
            metrics: root.metrics
            textStyle: UiText.Title
            text: root.title
        }
    }

    UiText {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: field.top
        anchors.bottomMargin: root.metrics.space3
        width: Math.min(implicitWidth, keyboard.width)
        metrics: root.metrics
        textStyle: UiText.Label
        elide: Text.ElideRight
        text: root.message
    }

    EntryField {
        id: field

        anchors.horizontalCenter: parent.horizontalCenter
        y: Math.round((root.metrics.contentTop + keyboard.y - height) / 2)
        // The Cancel button fits beside the field, which stays in place
        // when the button comes and goes.
        width: Math.round(Math.min(root.metrics.textFieldWidth, keyboard.width - 2 * (cancel.width + root.metrics.space4)))
        metrics: root.metrics
        entry: root.entry
        title: root.title
    }

    UiText {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: field.bottom
        anchors.topMargin: root.metrics.space3
        visible: !root.entry.ready
        metrics: root.metrics
        textStyle: UiText.Label
        color: Tokens.textSecondary
        text: root.entry.empty && root.emptyText !== "" ? root.emptyText : Strings.atLeast(root.entry.minimum)
    }

    PillButton {
        id: cancel

        visible: root.entry.touch
        anchors.left: keyboard.left
        anchors.leftMargin: keyboard.inset
        anchors.verticalCenter: field.verticalCenter
        metrics: root.metrics
        text: Strings.cancel

        Accessible.role: Accessible.Button
        Accessible.name: text

        MultiPointTouchArea {
            anchors.fill: parent
            mouseEnabled: false
            onPressed: root.entry.cancel()
        }
    }

    Keyboard {
        id: keyboard

        anchors.horizontalCenter: parent.horizontalCenter
        y: Math.round(root.metrics.contentBottom) - height
        width: Math.round(Math.min(root.metrics.keyboardMaxWidth, root.width - 2 * root.metrics.marginX))
        height: Math.round(Math.min(root.metrics.keyboardMaxHeight, root.metrics.contentBottom - root.metrics.contentTop - root.metrics.textFieldZone))
        metrics: root.metrics
        entry: root.entry
        buttonLabels: root.shell.buttonLabels
    }

    HintBar {
        visible: !root.entry.touch
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        metrics: root.metrics
        buttonLabels: root.shell.buttonLabels
        hints: [
            {
                button: HintBar.Back,
                label: root.entry.variants.length > 0 ? Strings.close : Strings.cancel
            }
        ]
    }
}
