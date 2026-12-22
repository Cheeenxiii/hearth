import QtQuick
import Hearth.Design
import Hearth.Shell

// "Who's playing?", before a game starts on a console with several profiles.
// The card is as wide as its row of profiles.
DialogTemplate {
    id: root

    readonly property real ringRoom: metrics.focusGap + metrics.focusRingWidth

    shown: shell.whoPlaysFocus >= 0
    cardWidth: Math.max(metrics.dialogWidth, tiles.width - 2 * ringRoom + 2 * metrics.space6)
    hints: [
        {
            button: HintBar.Back,
            label: qsTr("Cancel")
        },
        {
            button: HintBar.Accept,
            label: qsTr("Choose")
        }
    ]

    Column {
        width: parent.width

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Title
            elide: Text.ElideRight
            text: qsTr("Who's playing?")
        }

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.textSecondary
            elide: Text.ElideRight
            text: root.shell.dialogTarget >= 0 ? root.shell.titleName(root.shell.dialogTarget) : ""
        }
    }

    // As wide as the card, where a row that scrolls is cut, with room for the
    // focus ring. The first disc is at the x of the text.
    Item {
        width: parent.width
        height: tiles.height

        Item {
            x: -root.metrics.space6
            y: -root.ringRoom
            width: root.cardWidth
            height: parent.height + 2 * root.ringRoom
            clip: tiles.overflows

            ProfileTiles {
                id: tiles

                x: root.metrics.space6 - root.ringRoom
                y: root.ringRoom
                shell: root.shell
                metrics: root.metrics
                available: root.width - 2 * root.metrics.marginX - 2 * root.metrics.space6
                focusIndex: root.shell.whoPlaysFocus
                markedIndex: root.shell.whoPlaysMarked
                showsFocus: root.active
                surface: Tokens.bgElevated
            }
        }
    }
}
