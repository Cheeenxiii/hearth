pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The USB drive that pictures go to, when several are connected.
DialogTemplate {
    id: root

    shown: shell.albumDriveFocus >= 0
    cardWidth: metrics.choiceWidth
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

    UiText {
        id: title

        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        //: The title of the list of the USB drives that pictures can be copied to.
        text: qsTr("Choose a drive")
    }

    RowList {
        id: list

        width: parent.width
        height: Math.min(contentHeight, root.maxContentHeight - title.height - root.spacing)
        metrics: root.metrics
        focusIndex: root.shell.albumDriveFocus

        Repeater {
            model: root.shell.albumDrives

            delegate: MenuRow {
                required property int index
                required property var modelData

                y: list.places[index]?.top ?? 0
                width: list.width
                metrics: root.metrics
                icon: "usb"
                text: modelData.label !== "" ? modelData.label : Strings.usbDrive
                value: Strings.size(modelData.bytes)
                cycles: false
                focused: index === root.shell.albumDriveFocus && root.active
            }
        }
    }
}
