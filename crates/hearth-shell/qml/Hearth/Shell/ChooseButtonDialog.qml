import QtQuick
import Hearth.Design
import Hearth.Shell

// Asks for the button of the controller that presses one of a game. Every
// button answers, so none has a hint.
DialogTemplate {
    id: root

    // Kept while the dialog fades out.
    property string button

    Binding on button {
        when: root.shown
        value: Strings.gameButton(root.shell.gameButtons[root.shell.buttonsFocus]?.mark ?? -1)
        restoreMode: Binding.RestoreNone
    }

    shown: shell.choosingButton
    hints: []

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        //: %1 is a button of a game's own console, such as "A" or "Start".
        text: qsTr("Press the button for %1").arg(root.button)
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("If another one uses that button, the two trade places. Wait a moment to change nothing.")
    }
}
