import QtQuick
import Hearth.Design
import Hearth.Shell

// How full the console's storage is, under the rows of Settings > Storage.
Column {
    id: root

    required property ShellController shell
    required property Metrics metrics

    spacing: metrics.space3

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Label
        color: Tokens.textSecondary
        //: Both are sizes: what is used, and what the storage holds.
        text: qsTr("%1 used of %2").arg(Strings.size(root.shell.storageTotalBytes - root.shell.storageFreeBytes)).arg(Strings.size(root.shell.storageTotalBytes))
    }

    // Each part has the colour of the dot of its row.
    Rectangle {
        id: bar

        readonly property list<real> parts: [root.shell.storageGamesBytes, root.shell.storageSavesBytes, root.shell.storageOtherBytes]
        // What the parts share, past the gaps and the least width of each: a
        // part too small to be seen still shows, and a full storage fits.
        readonly property real shared: width - parts.length * (root.metrics.usageGap + root.metrics.usageLeast)
        readonly property list<color> colours: [Tokens.usageGames, Tokens.usageSaves, Tokens.usageOther]

        width: parent.width
        height: root.metrics.usageHeight
        radius: root.metrics.radiusSmall
        color: Tokens.usageFree

        Row {
            spacing: root.metrics.usageGap

            Repeater {
                model: bar.parts.length

                Rectangle {
                    required property int index

                    width: root.metrics.usageLeast + bar.shared * bar.parts[index] / root.shell.storageTotalBytes
                    height: bar.height
                    visible: bar.parts[index] > 0
                    topLeftRadius: x === 0 ? bar.radius : 0
                    bottomLeftRadius: topLeftRadius
                    color: bar.colours[index]
                }
            }
        }
    }

    Row {
        visible: root.shell.storageFullness !== Shell.StorageRoomy
        width: parent.width
        spacing: root.metrics.space3

        Icon {
            id: icon

            size: root.metrics.iconSize
            name: "warning"
            color: Tokens.warning
        }

        UiText {
            anchors.verticalCenter: lineCount > 1 ? undefined : icon.verticalCenter
            width: parent.width - icon.width - parent.spacing
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.warning
            wrapMode: Text.Wrap
            text: root.shell.storageFullness === Shell.StorageOutOfRoom ? qsTr("Storage is full. Games can't save until you make room.") : qsTr("Storage is almost full. Remove games you no longer play.")
        }
    }
}
