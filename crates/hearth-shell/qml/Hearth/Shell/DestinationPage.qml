pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The games of the console that a game found on a drive may go into, as an update or an
// add-on.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused element is drawn focused.
    required property bool showsFocus
    // Whether the screen has the focus, and its edges answer.
    property bool active: false

    StageTemplate {
        anchors.fill: parent
        shell: root.shell
        metrics: root.metrics
        active: root.active
        //: Of an update or an add-on found on a USB drive.
        title: qsTr("Which game is it for?")
        //: %1 is the name of what was found on a USB drive.
        body: qsTr("Choose the game that “%1” updates or adds to.").arg(root.shell.foundTitle(root.shell.destinationFind))

        ChoiceList {
            id: list

            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            metrics: root.metrics
            showsFocus: root.showsFocus
            focusIndex: root.shell.destinationFocus
            maxHeight: parent.height
            rows: root.shell.destinations.map(game => ({
                        //: What is on the USB drive is for none of the games of the console.
                        text: game < 0 ? qsTr("A new game") : root.shell.titleName(game),
                        checked: game === root.shell.importGoesInto[root.shell.destinationFind]
                    }))
        }

        ScrollIndicator {
            anchors.left: list.right
            anchors.leftMargin: root.metrics.space4
            y: list.y
            height: list.height
            metrics: root.metrics
            total: list.contentHeight
            shown: list.height
            from: list.contentY
        }
    }
}
