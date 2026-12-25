import QtQuick
import Hearth.Design
import Hearth.Shell

// The on-screen keyboard over a program, which holds the text. The window
// covers the output, transparent but for the panel of the keys.
// Specification: docs/design/keyboard.md, "Over a program".
Item {
    id: root

    required property ShellController shell
    // Of the panel it is on, in millimetres; 0 on an external screen.
    property real panelHeight: Panels.height(Screen.name, shell.builtInPanels)
    // Set by the host when it maps the window, and cleared when the window
    // must go; the panel then slides out, and `dismissed` follows.
    property bool mapped: false
    readonly property TextEntryView entry: shell.programKeyboard
    readonly property bool atTop: shell.programKeyboardAtTop
    readonly property bool gone: !mapped && panel.opacity === 0
    // Where a finger types: any other goes to the program.
    readonly property rect keys: Qt.rect(0, atTop ? 0 : height - panel.height, width, panel.height)

    signal dismissed

    onGoneChanged: {
        if (gone)
            dismissed();
    }

    Metrics {
        id: metrics

        viewWidth: root.width
        viewHeight: root.height
        panelHeight: root.panelHeight
        uiScale: root.shell.uiScale
    }

    Rectangle {
        id: panel

        readonly property real edge: root.atTop ? 0 : root.height - height
        readonly property real slide: root.atTop ? -metrics.panelSlide : metrics.panelSlide

        width: parent.width
        height: keyboard.height + close.height + 3 * metrics.space4
        y: root.mapped || Motion.reduced ? edge : edge + slide
        opacity: root.mapped ? 1 : 0
        color: Tokens.bgBase

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationFast
                easing.type: root.mapped ? Tokens.easingEnter : Tokens.easingExit
            }
        }

        Keyboard {
            id: keyboard

            anchors.horizontalCenter: parent.horizontalCenter
            y: metrics.space4
            width: Math.round(Math.min(metrics.keyboardMaxWidth, root.width - 2 * metrics.marginX))
            height: Math.round(metrics.narrow ? root.height / 2 : metrics.keyboardMaxHeight)
            metrics: metrics
            entry: root.entry
            active: root.mapped
            buttonLabels: root.shell.buttonLabels
            word: Strings.keyWord
            spokenName: Strings.keyName
            onTouched: (finger, phase, x, y) => root.shell.touchKeyboard(finger, phase, x, y)
        }

        PillButton {
            id: close

            anchors.left: keyboard.left
            anchors.leftMargin: keyboard.inset
            anchors.top: keyboard.bottom
            anchors.topMargin: metrics.space4
            visible: root.entry.touch
            metrics: metrics
            text: Strings.close

            Accessible.role: Accessible.Button
            Accessible.name: text

            MultiPointTouchArea {
                anchors.fill: parent
                mouseEnabled: false
                onPressed: root.shell.cancelText()
            }
        }

        HintBar {
            anchors.right: keyboard.right
            anchors.rightMargin: keyboard.inset
            anchors.bottomMargin: metrics.space4 + Math.round((close.height - height) / 2)
            visible: !root.entry.touch
            metrics: metrics
            buttonLabels: root.shell.buttonLabels
            confirmsRight: root.shell.confirmsRight
            hints: {
                const variantsOpen = root.entry.variants.length > 0;
                const back = {
                    button: HintBar.Back,
                    label: variantsOpen ? qsTr("Back") : Strings.close
                };
                const accents = {
                    button: HintBar.Accept,
                    label: Strings.holdForAccents
                };
                // Close keeps its place as the other one comes and goes.
                return root.entry.focusHasForms && !variantsOpen ? [accents, back] : [back];
            }
        }
    }

    Connections {
        target: root.shell
        enabled: root.mapped

        function onBoundaryReached(direction) {
            if (direction !== Controller.InPlace)
                keyboard.nudge(direction);
        }
    }
}
