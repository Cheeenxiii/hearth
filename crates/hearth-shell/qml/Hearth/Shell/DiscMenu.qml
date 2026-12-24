pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The discs of the game in front, over quick access: the one chosen goes in
// the drive of the game's console.
DialogTemplate {
    id: root

    shown: shell.discFocus >= 0
    active: shown && shell.powerFocus < 0 && shell.criticalFocus < 0 && !shell.lostDialogOpen
    hints: [
        {
            button: HintBar.Back,
            label: qsTr("Back")
        },
        {
            button: HintBar.Accept,
            label: qsTr("Choose")
        }
    ]

    UiText {
        id: title

        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        //: The title of the list of the discs of a game that comes on several.
        text: qsTr("Change disc")
    }

    Item {
        readonly property real room: root.maxContentHeight - title.height - root.spacing
        readonly property real rowHeight: list.items[0]?.height ?? root.metrics.rowHeight

        width: parent.width
        height: Math.min(list.contentHeight, Math.floor(room / rowHeight) * rowHeight)

        RowList {
            id: list

            anchors.fill: parent
            metrics: root.metrics
            focusIndex: root.shell.discFocus

            Repeater {
                model: root.shell.discNumbers

                delegate: ChoiceRow {
                    required property int index
                    required property int modelData

                    y: list.places[index]?.top ?? 0
                    width: list.width
                    metrics: root.metrics
                    //: %1 is the number written on a disc of a game.
                    text: qsTr("Disc %L1").arg(modelData)
                    checked: index === root.shell.currentDisc
                    focused: index === root.shell.discFocus && root.active
                }
            }
        }

        ScrollIndicator {
            anchors.left: parent.right
            anchors.leftMargin: root.metrics.space3
            height: parent.height
            metrics: root.metrics
            total: list.contentHeight
            shown: list.height
            from: list.scroll
        }
    }
}
