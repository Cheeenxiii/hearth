import QtQuick
import Hearth.Design

// How something takes the place of another: `CrossFade on opacity {}` on both.
// The one that leaves is gone before the next one appears, so that their texts
// never mix.
Behavior {
    id: root

    SequentialAnimation {
        PauseAnimation {
            duration: root.targetValue > 0 ? Tokens.durationLeave : 0
        }
        NumberAnimation {
            duration: root.targetValue > 0 ? Tokens.durationSlow - Tokens.durationLeave : Tokens.durationLeave
            easing.type: root.targetValue > 0 ? Tokens.easingEnter : Tokens.easingExit
        }
    }
}
