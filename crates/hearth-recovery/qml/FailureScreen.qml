pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Recovery

// Shown when the shell cannot start (lifecycle.md, "Unrecoverable failure"):
// under the wordmark, what happened and the two ways out.
Item {
    id: root

    required property RecoveryController controller
    required property Metrics metrics

    Column {
        anchors.centerIn: parent
        width: Math.min(root.metrics.bootMessageWidth, parent.width - 2 * root.metrics.marginX)
        spacing: root.metrics.space6

        Wordmark {
            anchors.horizontalCenter: parent.horizontalCenter
            metrics: root.metrics
        }

        Column {
            width: parent.width
            spacing: root.metrics.space3

            UiText {
                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Title
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: qsTr("The console couldn't start")
            }

            UiText {
                width: parent.width
                metrics: root.metrics
                color: Tokens.textSecondary
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: qsTr("Restart it. If this keeps happening, a factory reset erases all data and may fix it.")
            }
        }

        Column {
            width: parent.width
            transform: Nudge {
                id: nudge

                metrics: root.metrics
            }

            Repeater {
                model: [qsTr("Restart"), qsTr("Factory reset")]

                delegate: RowFrame {
                    id: row

                    required property int index
                    required property string modelData

                    width: parent.width
                    metrics: root.metrics
                    focused: index === root.controller.row && !root.controller.confirming
                    held: root.controller.pending

                    UiText {
                        anchors.verticalCenter: parent.verticalCenter
                        x: row.contentX
                        metrics: root.metrics
                        color: row.tint
                        text: row.modelData
                    }
                }
            }
        }
    }

    HintBar {
        visible: !root.controller.confirming
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        metrics: root.metrics
        buttonLabels: root.controller.buttonLabels
        confirmsRight: root.controller.confirmsRight
        hints: root.controller.pending ? [] : [
            {
                button: HintBar.Accept,
                label: qsTr("Choose")
            }
        ]
    }

    EraseDialog {
        id: eraseDialog

        controller: root.controller
        metrics: root.metrics
    }

    Connections {
        target: root.controller

        function onBoundaryReached(direction) {
            if (root.controller.confirming)
                eraseDialog.nudge(direction);
            else
                nudge.play(direction);
        }
    }
}
