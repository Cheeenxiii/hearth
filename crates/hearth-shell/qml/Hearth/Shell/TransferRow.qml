import QtQuick
import Hearth.Design
import Hearth.Shell

// An entry of the list of transfers: its cover, its title, its size, where it
// comes from, how much of it is done and the time left.
RowFrame {
    id: root

    // As `ShellController.transfers` has it.
    required property var transfer
    readonly property bool copies: transfer.state === Shell.TransferCopying
    readonly property bool needsPlayer: Strings.transferNeedsPlayer(transfer.state)

    leadingWidth: metrics.rowArt
    textHeight: metrics.bodyLine + (1 + status.lineCount) * metrics.captionLine

    GameTile {
        x: root.metrics.rowPadding
        anchors.verticalCenter: parent.verticalCenter
        width: root.metrics.rowArt
        height: root.metrics.rowArt
        radius: root.metrics.radiusSmall
        metrics: root.metrics
        name: title.text
        cover: root.transfer.cover
        coverSize: width
        showsTitle: false
    }

    Item {
        anchors.verticalCenter: parent.verticalCenter
        x: root.contentX
        width: root.width - x - root.metrics.rowPadding
        height: root.textHeight

        UiText {
            id: title

            anchors.right: size.left
            anchors.left: parent.left
            anchors.rightMargin: root.metrics.space4
            metrics: root.metrics
            elide: Text.ElideRight
            color: root.tint
            text: root.transfer.title !== "" ? root.transfer.title : Strings.gameCount(root.transfer.games)
        }

        UiText {
            id: size

            anchors.right: parent.right
            metrics: root.metrics
            color: root.focused ? root.tint : Tokens.textSecondary
            text: Strings.size(root.transfer.total)
        }

        UiText {
            id: origin

            anchors.top: title.bottom
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Caption
            color: Tokens.textSecondary
            elide: Text.ElideRight
            text: root.transfer.origin !== "" ? root.transfer.origin : Strings.drive(root.transfer.drive)
        }

        UiText {
            id: status

            anchors.top: origin.bottom
            anchors.left: parent.left
            anchors.right: remaining.visible ? remaining.left : parent.right
            anchors.rightMargin: remaining.visible ? root.metrics.space2 : 0
            metrics: root.metrics
            textStyle: UiText.Caption
            color: root.needsPlayer ? Tokens.warning : Tokens.textSecondary
            wrapMode: Text.Wrap
            font.features: {
                "tnum": 1
            }
            text: Strings.transferState(root.transfer)
        }

        UiText {
            id: remaining

            anchors.top: origin.bottom
            anchors.right: parent.right
            visible: root.copies && root.transfer.remaining >= 0
            metrics: root.metrics
            textStyle: UiText.Caption
            color: Tokens.textSecondary
            text: Strings.timeLeft(root.transfer.remaining)
        }
    }
}
