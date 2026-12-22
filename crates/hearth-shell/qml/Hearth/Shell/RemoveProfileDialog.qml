import QtQuick
import Hearth.Design
import Hearth.Shell

// Removing a profile, over its page.
QuestionDialog {
    id: root

    shown: shell.homeDialog === Shell.RemoveProfileDialog
    focusIndex: shell.homeDialogFocus
    //: A button: deletes the profile.
    confirmation: qsTr("Remove")

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        //: %1 is the name of a profile.
        title: qsTr("Remove %1?").arg(Strings.profileName(root.shell.chosenProfile))

        Avatar {
            width: root.metrics.dialogArt
            metrics: root.metrics
            picture: root.shell.avatarSource(root.shell.chosenProfile.avatar)
        }
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("Its saves and play history will be deleted. This can't be undone.")
    }
}
