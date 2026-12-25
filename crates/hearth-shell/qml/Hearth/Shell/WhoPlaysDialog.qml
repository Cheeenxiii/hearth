import QtQuick
import Hearth.Design
import Hearth.Shell

// "Who's playing?", or "Who's watching?", before a game or an app starts on a console with several profiles.
// The card is as wide as its row of profiles, or as a row of three when there
// are two, which are then centred.
DialogTemplate {
    id: root

    shown: shell.whoPlaysFocus >= 0
    takesTouch: true
    cardWidth: Math.max(header.titleWidth, Math.max(tiles.width, tiles.widthOf(3)) - 2 * tiles.ringRoom) + 2 * metrics.dialogPadding
    spacing: metrics.space6
    hints: [
        {
            button: HintBar.Back,
            label: Strings.cancel
        },
        {
            button: HintBar.Accept,
            label: qsTr("Choose")
        }
    ]

    DialogHeader {
        id: header

        width: parent.width
        metrics: root.metrics
        //: Before an app opens, such as one for films.
        title: root.shell.titleIsApp(root.shell.dialogTarget) ? qsTr("Who's watching?") : qsTr("Who's playing?")
        subtitle: root.shell.dialogTarget >= 0 ? root.shell.titleName(root.shell.dialogTarget) : ""

        GamePicture {
            width: root.metrics.dialogArt
            radius: root.metrics.radiusMedium
            metrics: root.metrics
            shell: root.shell
            game: root.shell.dialogTarget
        }
    }

    // As wide as the card, where a row that scrolls is cut, with room for the
    // focus ring. A row as wide as the card starts at the x of the header.
    Item {
        width: parent.width
        height: tiles.height

        Item {
            x: -root.metrics.dialogPadding
            y: -tiles.ringRoom
            width: root.cardWidth
            height: parent.height + 2 * tiles.ringRoom
            clip: tiles.overflows

            ProfileTiles {
                id: tiles

                x: Math.round(overflows ? root.metrics.dialogPadding - ringRoom : (parent.width - width) / 2)
                y: ringRoom
                shell: root.shell
                metrics: root.metrics
                available: root.width - 2 * root.metrics.marginX - 2 * root.metrics.dialogPadding
                focusIndex: root.shell.whoPlaysFocus
                markedIndex: root.shell.whoPlaysMarked
                showsFocus: root.active
                surface: Tokens.bgElevated
                takesTouch: root.active
                onTapped: (index, finger) => root.shell.touchTapped(finger, Shell.WhoPlaysProfiles, index)
            }
        }
    }
}
