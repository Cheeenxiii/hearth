import QtQuick
import Hearth.Design
import Hearth.Shell

// Puts the players in order: each controller in turn takes the next number.
StageTemplate {
    id: root

    readonly property int next: shell.playerOrder.length + 1
    readonly property var hints: [
        {
            button: HintBar.Back,
            label: qsTr("Back")
        },
        {
            button: HintBar.Accept,
            //: What a button does: its controller becomes that of the next player.
            label: qsTr("Assign")
        }
    ]

    title: Strings.changePlayerOrder
    //: A picture of the button shows under the text. %1 is the number of a
    //: player, from 1.
    body: qsTr("Press this button on the controller for player %L1.").arg(next)

    ChoiceList {
        anchors.verticalCenter: parent.verticalCenter
        width: parent.width
        maxHeight: parent.height
        metrics: root.metrics
        showsFocus: false
        focusIndex: root.next - 1
        // The name that takes the place of the number leaves the dot to tell it.
        rows: Array.from({
            length: root.shell.playerOrderLength
        }, (_, i) => ({
                    player: i + 1,
                    //: %1 is the number of a player, from 1.
                    text: root.shell.playerOrder[i] || qsTr("Player %L1").arg(i + 1)
                }))
    }
}
