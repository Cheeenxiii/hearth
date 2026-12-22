import QtQuick
import Hearth.Design
import Hearth.Shell

// A stage: what happens on the left, what to do about it on the right, both
// centred between the status bar and the hints.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property string title
    required property string body
    // Whether the stage has the focus, and its edges answer.
    property bool active: false
    default property alias controls: controlColumn.data

    Item {
        id: band

        anchors.left: parent.left
        anchors.right: parent.right
        y: root.metrics.contentTop
        height: root.metrics.contentBottom - y

        Column {
            x: root.metrics.marginX
            anchors.verticalCenter: parent.verticalCenter
            // Clear of the controls on a narrow screen.
            width: Math.min(root.metrics.stageTextWidth, controlColumn.x - root.metrics.space5 - x)
            spacing: root.metrics.space4

            UiText {
                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Display
                wrapMode: Text.Wrap
                text: root.title
            }

            UiText {
                width: parent.width
                metrics: root.metrics
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                text: root.body
            }
        }

        Column {
            id: controlColumn

            x: root.width / 2 + root.metrics.stageControlOffset
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(root.metrics.stageControlWidth, root.width - root.metrics.marginX - x)
            spacing: root.metrics.space3
            transform: Nudge {
                id: nudge

                metrics: root.metrics
            }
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
