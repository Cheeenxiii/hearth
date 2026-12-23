pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// How to prepare a USB drive on a computer. The only screen that names file
// types.
StageTemplate {
    id: root

    title: qsTr("Prepare a USB drive")
    body: qsTr("To show a cover, put a PNG or JPEG image with the same name next to a game.")

    Column {
        anchors.verticalCenter: parent.verticalCenter
        width: parent.width
        spacing: root.metrics.space5

        Repeater {
            model: [qsTr("On a computer, format the drive as exFAT or FAT32."),
                //: %1 is a list of file name extensions: ".sfc, .md".
                qsTr("Copy your games anywhere on the drive: .hearth packages, game files (%1), or the whole folder of a Windows game.").arg(root.shell.gameExtensions), qsTr("Plug the drive into the console and choose Import.")]

            delegate: Row {
                id: row

                required property int index
                required property string modelData

                width: parent?.width ?? 0
                spacing: root.metrics.space4

                UiText {
                    id: number

                    metrics: root.metrics
                    color: Tokens.textTertiary
                    font.features: {
                        "tnum": 1
                    }
                    text: row.index + 1
                }

                UiText {
                    width: row.width - number.width - row.spacing
                    metrics: root.metrics
                    wrapMode: Text.Wrap
                    text: row.modelData
                }
            }
        }
    }
}
