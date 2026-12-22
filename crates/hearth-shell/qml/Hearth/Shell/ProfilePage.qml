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
            text: Strings.profileName(root.shell.chosenProfile)
        }

        Column {
            id: rows

            width: parent.width

            Repeater {
                model: root.shell.profileRows

                delegate: MenuRow {
                    required property int index
                    required property int modelData
                    readonly property bool removes: modelData === Shell.RemoveProfileRow

                    width: rows.width
                    metrics: root.metrics
                    text: {
                        if (removes)
                            return qsTr("Remove profile");
                        //: The picture that stands for a player.
                        return qsTr("Picture");
                    }
                    icon: removes ? "trash" : "user"
                    opensPage: !removes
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
        picture: root.shell.avatarSource(root.shell.chosenProfile.avatar)
    }
}
