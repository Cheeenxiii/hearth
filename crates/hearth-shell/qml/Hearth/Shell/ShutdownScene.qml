import QtQuick
import Hearth.Design
import Hearth.Shell

// Covers a window once the console restarts or powers off.
Rectangle {
    id: root

    required property ShellController shell

    anchors.fill: parent
    opacity: shell.screen === Shell.ShuttingDown ? 1 : 0
    visible: opacity > 0
    color: Tokens.bgBase

    Behavior on opacity {
        NumberAnimation {
            duration: Tokens.durationSlow
            easing.type: Tokens.easingMove
        }
    }
}
