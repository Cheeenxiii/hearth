import QtQuick
import Hearth.Design
import Hearth.Shell

// A panel from the left over home (T5): a header, then rows, which alone
// scroll, above the panel's own hints. The caller places its rows by `places`,
// as in a RowList.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property bool open
    // Whether no layer is over the panel, so that it shows its focus.
    required property bool showsFocus
    readonly property bool active: open && showsFocus
    property alias header: headerArea.data
    default property alias rows: list.flickableData
    readonly property real rowsWidth: list.width
    property var places: []
    property int focusIndex: -1
    // Under the last row, for what follows it.
    property real footerHeight: 0
    property alias hints: hintBar.hints

    opacity: open ? 1 : 0
    visible: opacity > 0

    Behavior on opacity {
        NumberAnimation {
            duration: Tokens.durationBase
            easing.type: root.open ? Tokens.easingEnter : Tokens.easingExit
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Tokens.scrim
    }

    Rectangle {
        width: root.metrics.overlayPanelWidth
        height: parent.height
        x: root.open || root.shell.reducedMotion ? 0 : -root.metrics.panelSlide
        color: Tokens.bgOverlay

        Behavior on x {
            NumberAnimation {
                duration: Tokens.durationBase
                easing.type: root.open ? Tokens.easingEnter : Tokens.easingExit
            }
        }

        Item {
            id: headerArea

            x: root.metrics.panelPaddingX
            y: root.metrics.panelPaddingY
            width: parent.width - 2 * x
            height: childrenRect.height
        }

        RowList {
            id: list

            anchors.top: headerArea.bottom
            anchors.topMargin: root.metrics.space5
            anchors.bottom: hintBar.top
            x: root.metrics.panelPaddingX
            width: parent.width - 2 * x
            metrics: root.metrics
            shell: root.shell
            places: root.places
            focusIndex: root.focusIndex
            endRoom: root.footerHeight + root.metrics.panelFade + root.metrics.space4
            transform: Nudge {
                id: nudge

                metrics: root.metrics
            }
        }

        EdgeFade {
            anchors.top: list.top
            anchors.left: list.left
            anchors.right: list.right
            height: root.metrics.panelFade
            surface: Tokens.bgOverlay
            opacity: Math.min(1, list.contentY / height)
        }

        EdgeFade {
            anchors.bottom: list.bottom
            anchors.left: list.left
            anchors.right: list.right
            height: root.metrics.panelFade
            surface: Tokens.bgOverlay
            atBottom: true
        }

        HintBar {
            id: hintBar

            opacity: root.active ? 1 : 0
            x: root.metrics.panelPaddingX
            metrics: root.metrics
            buttonLabels: root.shell.buttonLabels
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
