pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// How to prepare a USB drive on a computer. The only screen that names file
// types.
StageTemplate {
    id: root

    title: qsTr("Prepare a USB drive")
    //: %1 is a list of file name extensions: ".sfc, .md".
    body: qsTr("Hearth takes .hearth packages, whole folders or installers of Windows games, and game files: %1. To show a cover, put a PNG or JPEG image with the same name next to a game.").arg(root.shell.gameExtensions)

    Column {
        // Under the text of the page, or beside it.
        x: root.stacked ? root.metrics.rowPadding : 0
        y: root.stacked ? root.metrics.space2 : (parent.height - height) / 2
        width: parent.width - x
        spacing: root.stacked ? root.metrics.space2 : root.metrics.space5

        Repeater {
            model: [qsTr("On a computer, format the drive as exFAT or FAT32."), qsTr("Copy your games anywhere on the drive."), qsTr("Plug the drive into the console.")]

            delegate: Row {
                id: row

                required property int index
                required property string modelData

                width: parent?.width ?? 0
                spacing: root.metrics.space4

                UiText {
                    id: number

                    metrics: root.metrics
                    textStyle: root.stacked ? UiText.Label : UiText.Body
                    color: Tokens.textTertiary
                    font.features: {
                        "tnum": 1
                    }
                    text: row.index + 1
                }

                UiText {
                    width: row.width - number.width - row.spacing
                    metrics: root.metrics
                    textStyle: number.textStyle
                    wrapMode: Text.Wrap
                    text: row.modelData
                }
            }
        }
    }
}
