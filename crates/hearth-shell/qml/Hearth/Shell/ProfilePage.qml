pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// A profile's page: its name and what can be changed, beside its avatar.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused row is drawn focused.
    required property bool showsFocus

    function icon(row) {
        switch (row) {
        case Shell.ProfileNameRow:
            return "pencil-simple";
        case Shell.ProfilePictureRow:
            return "user";
        default:
            return "trash";
        }
    }

    function label(row) {
        switch (row) {
        case Shell.ProfileNameRow:
            return qsTr("Name");
        case Shell.ProfilePictureRow:
            return qsTr("Picture");
        default:
            return qsTr("Remove profile");
        }
    }

    Column {
        x: root.metrics.marginX
        y: root.metrics.contentTop
        width: root.width / 2 - x
        spacing: root.metrics.space4

        UiText {
            x: root.metrics.rowPadding
            width: parent.width - 2 * x
            metrics: root.metrics
            textStyle: UiText.Title
            elide: Text.ElideRight
            text: root.shell.chosenProfile.name
        }

        Column {
            id: rows

            width: parent.width

            Repeater {
                model: root.shell.profileRows

                delegate: MenuRow {
                    required property int index
                    required property int modelData

                    width: rows.width
                    metrics: root.metrics
                    text: root.label(modelData)
                    icon: root.icon(modelData)
                    opensPage: modelData !== Shell.RemoveProfileRow
                    focused: root.showsFocus && index === root.shell.profileRowFocus
                }
            }
        }
    }

    Avatar {
        x: root.width / 2 + root.metrics.space5
        y: root.metrics.contentTop
        width: root.metrics.profileAvatar
        metrics: root.metrics
        avatar: root.shell.chosenProfile.avatar
    }
}
