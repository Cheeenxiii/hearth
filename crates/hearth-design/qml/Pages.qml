pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// Pages that take the place of one another, all declared inside, of which the
// caller makes one visible. When `page` changes, the picture of the page that
// leaves stays as it was and fades out, whatever its elements have become,
// then the next page fades in.
Item {
    id: root

    // Tells the page that shows from the others.
    required property string page
    // The picture that shows it; the other one is of the page that left.
    property int current: 0
    default property alias content: view.data

    onPageChanged: current = 1 - current

    Item {
        id: view

        anchors.fill: parent
    }

    component Picture: ShaderEffectSource {
        required property int index

        anchors.fill: parent
        sourceItem: view
        hideSource: true
        live: index === root.current
        opacity: live ? 1 : 0
        visible: opacity > 0

        CrossFade on opacity {}
    }

    Picture {
        index: 0
    }

    Picture {
        index: 1
    }
}
