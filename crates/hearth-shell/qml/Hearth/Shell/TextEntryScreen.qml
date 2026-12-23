import QtQuick
import Hearth.Design
import Hearth.Shell

// T8 Text entry: asks for one line of text, with the on-screen keyboard.
// Specification: docs/design/keyboard.md.
Rectangle {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether no layer is over text entry.
    required property bool active
    readonly property TextEntryView entry: shell.textEntry
    // Whether nothing behind it shows, so that it need not be drawn.
    readonly property bool covers: opacity === 1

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
        shell: root.shell

        UiText {
            width: Math.min(implicitWidth, root.width - 2 * root.metrics.marginX)
            metrics: root.metrics
            textStyle: UiText.Title
            elide: Text.ElideRight
            text: field.title
        }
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
        onCaretRequested: position => root.shell.placeTextCaret(position)
        title: Strings.entryTitle(root.entry.subject, root.shell.joinedNetwork)
    }

    UiText {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.top: field.bottom
        anchors.topMargin: root.metrics.space3
        visible: !root.entry.ready
        metrics: root.metrics
        textStyle: UiText.Label
        color: Tokens.textSecondary
        text: root.entry.empty && !root.entry.password ? Strings.enterName : Strings.atLeast(root.entry.minimum)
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
            onPressed: root.shell.cancelText()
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
        active: root.active
        buttonLabels: root.shell.buttonLabels
        onTouched: (finger, phase, x, y) => root.shell.touchKeyboard(finger, phase, x, y)
    }

    HintBar {
        visible: root.active && !root.entry.touch
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        metrics: root.metrics
        buttonLabels: root.shell.buttonLabels
        hints: {
            const variantsOpen = root.entry.variants.length > 0;
            const back = {
                button: HintBar.Back,
                label: variantsOpen ? Strings.close : Strings.cancel
            };
            const accents = {
                button: HintBar.Accept,
                label: Strings.holdForAccents
            };
            // Cancel keeps its place as the other one comes and goes.
            return root.entry.focusHasForms && !variantsOpen ? [accents, back] : [back];
        }
    }

    Connections {
        target: root.shell
        enabled: root.entry.open && root.active

        function onBoundaryReached(direction) {
            if (direction === Controller.InPlace)
                field.nudge();
            else
                keyboard.nudge(direction);
        }
    }
}
