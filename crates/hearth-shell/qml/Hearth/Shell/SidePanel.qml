import QtQuick
import Hearth.Design
import Hearth.Shell

// A panel from the left over the screen that opened it: what it is about, a
// list of rows, and the hints.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property bool open
    // Whether no layer is over the panel, so that it shows its focus.
    required property bool showsFocus
    required property int focusIndex
    // The label of A on the focused row.
    property string acceptLabel: qsTr("Choose")
    readonly property bool active: open && showsFocus
    readonly property alias list: list
    property alias header: subject.data
    default property alias rows: list.flickableData

    enabled: open
    opacity: open ? 1 : 0
    visible: opacity > 0
    // The panel opens unscrolled.
    onVisibleChanged: list.scroll = 0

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
            anchors.topMargin: root.metrics.narrow ? root.metrics.space3 : root.metrics.space5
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

        Fade {
            anchors.top: list.top
            opacity: Math.min(1, list.contentY / height)
        }

        Fade {
            anchors.bottom: list.bottom
            rotation: 180
            opacity: Math.min(1, (list.contentHeight - list.contentY - list.height) / height)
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
                    label: root.acceptLabel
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

    // From the panel, at its top, to the rows that scroll under it.
    component Fade: Rectangle {
        width: parent.width
        height: root.metrics.panelFade
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Tokens.bgOverlay
            }
            GradientStop {
                position: 1
                color: Qt.alpha(Tokens.bgOverlay, 0)
            }
        }
    }
}
