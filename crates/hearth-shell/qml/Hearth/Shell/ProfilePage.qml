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
    readonly property string name: Strings.profileName(shell.chosenProfile)

    Column {
        x: root.metrics.marginX
        y: root.metrics.contentTop
        width: avatar.x - root.metrics.space5 - x
        spacing: root.metrics.space4

        UiText {
            x: root.metrics.rowPadding
            width: parent.width - 2 * x
            // On one line, elided text takes the font's own height.
            height: root.metrics.titleLine
            metrics: root.metrics
            textStyle: UiText.Title
            elide: Text.ElideRight
            text: root.name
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
                    text: {
                        switch (modelData) {
                        case Shell.ProfileNameRow:
                            //: What a player is called.
                            return qsTr("Name");
                        case Shell.ProfilePictureRow:
                            //: The picture that stands for a player.
                            return qsTr("Picture");
                        default:
                            return qsTr("Delete profile");
                        }
                    }
                    icon: {
                        switch (modelData) {
                        case Shell.ProfileNameRow:
                            return "pencil-simple";
                        case Shell.ProfilePictureRow:
                            return "user";
                        default:
                            return "trash";
                        }
                    }
                    value: modelData === Shell.ProfileNameRow ? root.name : ""
                    cycles: false
                    opensPage: modelData !== Shell.RemoveProfileRow
                    focused: root.showsFocus && index === root.shell.profileRowFocus
                }
            }
        }
    }

    Avatar {
        id: avatar

        x: root.metrics.narrow ? root.width - root.metrics.marginX - width : root.width / 2 + root.metrics.space5
        y: root.metrics.contentTop
        width: root.metrics.profileAvatar
        metrics: root.metrics
        picture: root.shell.avatarSource(root.shell.chosenProfile.avatar)
    }
}
