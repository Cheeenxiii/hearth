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
        case Shell.AnswerTransfer:
            //: Goes to the questions that a game asks before it installs.
            return qsTr("Answer");
        case Shell.OpenTransfer:
            //: Shows what a game that couldn't be installed has to say.
            return qsTr("Open");
        default:
            return qsTr("Resume");
        }
    }

    PanelTransferHeader {
        width: parent.width
        metrics: root.metrics
        transfer: root.transfer
        captions: root.transfer.title === undefined ? [] : [root.transfer.origin !== "" ? root.transfer.origin : Strings.drive(root.transfer.drive), Strings.size(root.transfer.total)]
    }
}
