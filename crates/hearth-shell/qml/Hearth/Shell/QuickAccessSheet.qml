pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Quick access on a narrow screen, from its bottom: what left and right
// adjust on rows, then the rest on one line of round buttons.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property bool open
    required property bool showsFocus
    // Whether the hints show.
    required property bool takesFocus
    // Of an entry: its Phosphor name, its label, whether it is a level and how high.
    required property var icon
    required property var label
    required property var isLevel
    required property var level
    required property var hints
    readonly property list<int> rows: shell.adjustedEntries
    readonly property list<int> buttons: shell.menuEntries.filter(entry => !rows.includes(entry))

    function isFocused(entry) {
        return showsFocus && shell.menuEntries[shell.menuFocus] === entry;
    }

    function play(direction) {
        nudge.play(direction);
    }

    width: parent.width
    height: hintBar.height + metrics.marginBottom + metrics.space5 + content.height + metrics.space4
    anchors.bottom: parent.bottom
    anchors.bottomMargin: open || Motion.reduced ? 0 : -metrics.panelSlide
    enabled: shell.screen === Shell.QuickAccess
    opacity: open ? 1 : 0

    Behavior on anchors.bottomMargin {
        enabled: !Motion.reduced

        SpringAnimation {
            spring: Tokens.panelSpring
            damping: Tokens.panelDamping
            epsilon: root.metrics.travelEpsilon
        }
    }
    Behavior on opacity {
        NumberAnimation {
            duration: Tokens.durationBase
            easing.type: root.open ? Tokens.easingEnter : Tokens.easingExit
        }
    }

    // It goes on behind the edge of the screen, for the spring to pass it.
    Rectangle {
        width: parent.width
        height: parent.height + root.metrics.panelSlide
        topLeftRadius: root.metrics.radiusDialog
        topRightRadius: root.metrics.radiusDialog
        color: Tokens.bgOverlay
    }

    Column {
        id: content

        x: root.metrics.marginX
        y: root.metrics.space4
        width: parent.width - 2 * x
        spacing: root.metrics.space3
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }

        Item {
            width: parent.width
            height: root.metrics.statusBarHeight

            UiText {
                anchors.verticalCenter: parent.verticalCenter
                width: status.x - root.metrics.space5
                metrics: root.metrics
                elide: Text.ElideRight
                text: root.shell.suspendedGame >= 0 ? root.shell.titleName(root.shell.suspendedGame) : ""
            }

            StatusGroup {
                id: status

                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                shell: root.shell
                metrics: root.metrics
            }
        }

        Column {
            x: -root.metrics.rowPadding
            width: parent.width - 2 * x

            Repeater {
                model: root.rows

                delegate: QuickAccessRow {
                    required property int modelData

                    entry: modelData
                    width: parent.width
                    shell: root.shell
                    metrics: root.metrics
                    icon: root.icon(entry)
                    text: root.label(entry)
                    isLevel: root.isLevel(entry)
                    level: root.level(entry)
                    focused: root.isFocused(entry)
                }
            }
        }

        Row {
            id: line

            readonly property var items: Array.from(children).filter(item => item instanceof NamedButton)
            // Every name shows when they all fit; otherwise that of the focused button.
            readonly property bool named: items.reduce((sum, item) => sum + item.fullWidth, (items.length - 1) * root.metrics.space3) <= content.width
            readonly property real taken: items.reduce((sum, item) => sum + item.width, 0)

            spacing: Math.min(root.metrics.space7, (content.width - taken) / Math.max(1, items.length - 1))
            anchors.horizontalCenter: parent.horizontalCenter

            Repeater {
                model: root.buttons

                delegate: NamedButton {
                    required property int modelData

                    metrics: root.metrics
                    icon: modelData === Shell.AirplaneEntry && root.shell.airplaneMode ? "check" : root.icon(modelData)
                    text: root.label(modelData)
                    named: line.named
                    held: root.shell.requestPending
                    focused: root.isFocused(modelData)
                }
            }
        }
    }

    HintBar {
        id: hintBar

        visible: root.takesFocus
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        metrics: root.metrics
        buttonLabels: root.shell.buttonLabels
        confirmsRight: root.shell.confirmsRight
        hints: root.hints
    }
}
