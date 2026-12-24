pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The page "Add": the places games come from, or the list of the transfers
// under way.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused element is drawn focused.
    required property bool showsFocus
    // Whether the screen has the focus, and its edges answer.
    property bool active: false

    readonly property var hints: [
        {
            button: HintBar.Back,
            label: qsTr("Back")
        },
        {
            button: HintBar.Accept,
            label: qsTr("Choose")
        }
    ]

    function title(): string {
        if (shell.transfersOpen)
            return qsTr("Transfers");
        //: The title of the page that brings games to the console.
        return qsTr("Add");
    }

    function label(row: int): string {
        //: A row of the page "Add": opens the list of what is being copied to the console.
        return row === Shell.TransfersRow ? qsTr("Transfers") : qsTr("USB drive");
    }

    function value(row: int): string {
        if (row === Shell.TransfersRow)
            return shell.transfers.length > 0 ? Strings.share(shell.transfers[0].copied, shell.transfers[0].total) : "";
        if (shell.addNewGames < 0)
            return "";
        return shell.addNewGames === 0 ? qsTr("No new games") : qsTr("%Ln new games", "", shell.addNewGames);
    }

    StageTemplate {
        id: stage

        anchors.fill: parent
        shell: root.shell
        metrics: root.metrics
        active: root.active
        title: root.title()
        body: root.shell.transfersOpen ? qsTr("Keep the USB drive connected until the end. You can go back home and play while games are copied.") : qsTr("Choose where your games come from.")

        Loader {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            sourceComponent: root.shell.transfersOpen ? transfers : origins
        }
    }

    Component {
        id: origins

        Column {
            Repeater {
                model: root.shell.addRows

                delegate: MenuRow {
                    required property int index
                    required property int modelData

                    width: stage.controlWidth
                    metrics: root.metrics
                    icon: modelData === Shell.TransfersRow ? "download-simple" : "usb"
                    text: root.label(modelData)
                    value: root.value(modelData)
                    opensPage: true
                    focused: root.showsFocus && index === root.shell.addFocus
                }
            }
        }
    }

    Component {
        id: transfers

        Column {
            Repeater {
                model: root.shell.transfers.length

                delegate: TransferRow {
                    required property int index

                    width: stage.controlWidth
                    metrics: root.metrics
                    transfer: root.shell.transfers[index]
                    focused: root.showsFocus
                }
            }
        }
    }
}
