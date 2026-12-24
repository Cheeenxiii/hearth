pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What can be done with one thing, in a panel from the left over its screen.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property bool open
    // Whether no layer is over the panel, so that it shows its focus.
    required property bool showsFocus
    required property list<int> entries
    required property int focusIndex
    // The label and the Phosphor name of an entry.
    required property var label
    required property var icon
    // The entries that open a page, and the one that stands apart from those
    // above it; -1 for none.
    property list<int> pages
    property int apart: -1
    readonly property bool active: open && showsFocus
    // What the panel is about.
    default property alias header: subject.data

    enabled: open
    opacity: open ? 1 : 0
    visible: opacity > 0

    Behavior on opacity {
        id: fade

        NumberAnimation {
            duration: fade.targetValue > 0 ? Tokens.durationBase : Tokens.durationLeave
            easing.type: fade.targetValue > 0 ? Tokens.easingEnter : Tokens.easingExit
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Tokens.scrim
    }

    Rectangle {
        width: root.metrics.overlayPanelWidth
        height: parent.height
        x: root.open || Motion.reduced ? 0 : -root.metrics.panelSlide
        color: Tokens.bgOverlay

        Behavior on x {
            enabled: !Motion.reduced

            SpringAnimation {
                spring: Tokens.panelSpring
                damping: Tokens.panelDamping
                epsilon: root.metrics.travelEpsilon
            }
        }

        // Behind the edge of the screen, for the spring to pass it.
        Rectangle {
            anchors.right: parent.left
            width: root.metrics.panelSlide
            height: parent.height
            color: parent.color
        }

        Item {
            id: subject

            x: root.metrics.panelPaddingX
            y: root.metrics.panelPaddingY
            width: parent.width - 2 * x
            height: childrenRect.height
        }

        RowList {
            id: list

            anchors.top: subject.bottom
            anchors.topMargin: root.metrics.space5
            anchors.bottom: hints.top
            x: root.metrics.panelPaddingX
            width: parent.width - 2 * x
            metrics: root.metrics
            focusIndex: root.focusIndex
            endRoom: root.metrics.panelFade + root.metrics.space4
            transform: Nudge {
                id: nudge

                metrics: root.metrics
            }

            Repeater {
                model: root.entries

                delegate: MenuRow {
                    required property int index
                    required property int modelData

                    gapAbove: modelData === root.apart ? root.metrics.space4 : 0
                    y: list.places[index]?.top ?? 0
                    width: list.width
                    metrics: root.metrics
                    text: root.label(modelData)
                    icon: root.icon(modelData)
                    opensPage: root.pages.includes(modelData)
                    focused: index === root.focusIndex && root.showsFocus
                }
            }
        }

        HintBar {
            id: hints

            opacity: root.showsFocus ? 1 : 0
            x: root.metrics.panelPaddingX
            metrics: root.metrics
            buttonLabels: root.shell.buttonLabels
            confirmsRight: root.shell.confirmsRight
            hints: [
                {
                    button: HintBar.Back,
                    label: qsTr("Back")
                },
                {
                    button: HintBar.Accept,
                    label: qsTr("Choose")
                }
            ]
        }
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
