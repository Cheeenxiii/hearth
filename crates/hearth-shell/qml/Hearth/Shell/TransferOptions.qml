import QtQuick
import Hearth.Design
import Hearth.Shell

// What can be done with one transfer, in a panel from the left over the list.
OptionsPanel {
    id: root

    // As `ShellController.transfers` has it.
    readonly property var transfer: shell.optionTransfer

    entries: shell.transferOptions
    focusIndex: shell.transferOptionFocus
    icon: entry => {
        switch (entry) {
        case Shell.PauseTransfer:
            return "pause";
        case Shell.RetryTransfer:
            return "arrow-clockwise";
        case Shell.RemoveTransfer:
            return "trash";
        default:
            return "play";
        }
    }

    label: entry => {
        switch (entry) {
        case Shell.PauseTransfer:
            return qsTr("Pause");
        case Shell.RetryTransfer:
            return qsTr("Try again");
        case Shell.RemoveTransfer:
            //: Takes a transfer off the list.
            return qsTr("Remove");
        case Shell.ContinueTransfer:
            return qsTr("Continue");
        default:
            return qsTr("Resume");
        }
    }

    header: PanelHeader {
        width: parent.width
        metrics: root.metrics
        name: root.transfer.title ?? ""
        captions: root.transfer.title === undefined ? [] : [root.transfer.origin, Strings.size(root.transfer.total)]

        GameTile {
            width: root.metrics.panelArt
            height: width
            metrics: root.metrics
            name: ""
            cover: root.transfer.cover ?? ""
            showsTitle: false
        }
    }
}
