pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// Pages that take the place of one another, all declared inside, of which the
// caller makes one visible. When `page` changes, the picture of the page that
// leaves stays as it was and fades out, whatever its elements have become,
// then the next page fades in. The picture must exist before the change, so the
// pages are always drawn through one.
//
// Nothing inside may be created asynchronously: a picture prepares hidden
// elements too, and a shape prepared before it is complete is never drawn
// (Qt 6.8).
Item {
    id: root

    // Tells the page that shows from the others. A change of the shell must change it
    // once, so it reads no binding that may follow later in that change.
    required property string page
    // The picture that shows it; the other one is of the page that left.
    property Picture current: first
    default property alias content: view.data

    // While the page that left still fades out, only the next one changes.
    onPageChanged: {
        if (current.opacity > 0)
            current = current === first ? second : first;
    }

    Item {
        id: view

        anchors.fill: parent
    }

    component Picture: ShaderEffectSource {
        id: picture

        anchors.fill: parent
        sourceItem: view
        hideSource: true
        live: picture === root.current
        opacity: live ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            id: fade

            SequentialAnimation {
                PauseAnimation {
                    duration: fade.targetValue > 0 ? Tokens.durationLeave : 0
                }
                NumberAnimation {
                    duration: fade.targetValue > 0 ? Tokens.durationSlow - Tokens.durationLeave : Tokens.durationLeave
                    easing.type: fade.targetValue > 0 ? Tokens.easingEnter : Tokens.easingExit
                }
            }
        }
    }

    Picture {
        id: first
    }

    Picture {
        id: second
    }
}
