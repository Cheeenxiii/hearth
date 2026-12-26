import QtQuick
import Hearth.Design
import Hearth.Shell

// A panel from the left over the page it is about: a header, a list whose rows
// are chosen from, and its hints (`docs/design/templates.md`, T5).
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property bool open
    // Whether no layer is over the panel, so that it shows its focus.
    required property bool showsFocus
    required property int focusIndex
    readonly property bool active: open && showsFocus
    readonly property alias places: entries.places
    readonly property alias rowWidth: entries.width
    property alias header: header.data
    default property alias rows: entries.flickableData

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

    // Behind the edge of the screen, for the spring to pass it.
    Rectangle {
        anchors.right: panel.left
        width: root.metrics.panelSlide
        height: parent.height
        color: panel.color
    }

    Rectangle {
        id: panel

        width: root.metrics.overlayPanelWidth
        height: parent.height
        x: root.open || Motion.reduced ? 0 : -root.metrics.panelSlide
        color: Tokens.bgOverlay
        // It leaves as it was, whatever its header and its rows have become.
        layer.enabled: root.visible
        layer.live: root.open

        Behavior on x {
            enabled: !Motion.reduced

            SpringAnimation {
                spring: Tokens.panelSpring
                damping: Tokens.panelDamping
                epsilon: root.metrics.travelEpsilon
            }
        }

        Item {
            id: header

            x: root.metrics.panelPaddingX
            y: root.metrics.panelPaddingY
            width: parent.width - 2 * x
            height: childrenRect.height
        }

        RowList {
            id: entries

            anchors.top: header.bottom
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
