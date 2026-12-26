pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What can be done with the focused picture, or with those picked, in a panel
// from the left over the album.
PanelTemplate {
    id: root

    // The one that the options are about; -1 when they are about several.
    readonly property int picture: !shell.albumSelecting ? shell.albumFocus : shell.albumTargets === 1 ? shell.albumPicked.indexOf(true) : -1
    readonly property bool single: picture >= 0
    readonly property bool copying: [Shell.CopyRunning, Shell.CopyStopping].includes(shell.albumCopyState)

    open: shell.albumOptionFocus >= 0
    focusIndex: shell.albumOptionFocus
    header: Column {
        width: parent.width

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Heading
            wrapMode: Text.Wrap
            maximumLineCount: 2
            elide: Text.ElideRight
            text: {
                void root.shell.albumRevision;
                const title = root.single ? root.shell.albumTitle(root.picture) : "";
                return title !== "" ? title : Strings.pictureCount(root.shell.albumTargets);
            }
        }

        UiText {
            visible: root.single
            height: root.metrics.captionLine
            metrics: root.metrics
            textStyle: UiText.Caption
            color: Tokens.textSecondary
            text: {
                void root.shell.albumRevision;
                return root.single ? Strings.moment(root.shell.albumMoment(root.picture)) : "";
            }
        }
    }

    Repeater {
        model: [
            {
                icon: "usb",
                text: qsTr("Copy to a USB drive"),
                //: Beside what a row of a menu does: it is being done.
                value: root.copying ? qsTr("Copying…") : root.shell.albumCopyRefusal >= 0 ? Strings.notice(root.shell.albumCopyRefusal, "", 0, 0) : "",
                held: root.shell.albumCopyRefusal >= 0
            },
            {
                icon: "trash",
                text: qsTr("Delete"),
                value: "",
                held: false
            }
        ]

        delegate: MenuRow {
            required property int index
            required property var modelData

            y: root.places[index]?.top ?? 0
            width: root.rowWidth
            metrics: root.metrics
            icon: modelData.icon
            text: modelData.text
            held: modelData.held
            value: modelData.value
            cycles: false
            focused: index === root.shell.albumOptionFocus && root.showsFocus
        }
    }
}
