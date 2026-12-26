pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The games found on a drive, each with a toggle, under the button that
// copies those chosen. The list scrolls by whole rows, the focused one with
// one row of context on each side.
Item {
    id: root

    required property Metrics metrics
    required property ShellController shell
    required property bool showsFocus

    readonly property string refusal: shell.importSelected === 0 ? qsTr("No game is included") : shell.importFits ? "" : qsTr("Not enough space")
    readonly property real headerHeight: header.height
    readonly property real contentLength: headerHeight + shell.importFound * ruler.implicitHeight

    // Once the heights it depends on have all changed.
    onContentLengthChanged: Qt.callLater(list.followFocus)

    // What a row shows of a game found by a scan.
    function entry(scan, index) {
        return {
            text: scan > 0 ? shell.foundTitle(index) : "",
            value: scan <= 0 ? "" : shell.foundOnConsole(index) ? qsTr("Already on the console") : !shell.foundRuns(index) ? qsTr("Can't run on this console") : Strings.size(shell.foundBytes(index))
        };
    }

    MenuRuler {
        id: ruler

        width: parent.width
        metrics: root.metrics
        leadingWidth: root.metrics.rowArt
        toggles: true
        count: root.shell.importFound

        // Read again when another scan replaces this one.
        readonly property int scan: root.shell.importScan

        function entry(index: int): var {
            return root.entry(scan, index);
        }
    }

    Flickable {
        id: list

        // Where the scroll settles.
        property real target: 0
        property real scroll: target
        readonly property real rowHeight: ruler.implicitHeight
        // Rows for what shows alone: a drive may hold thousands of games.
        readonly property int rows: Math.min(root.shell.importFound, Math.ceil(height / rowHeight) + 1)
        readonly property int firstRow: Math.max(0, Math.min(root.shell.importFound - rows, Math.floor((scroll - root.headerHeight) / rowHeight)))

        function followFocus() {
            const focus = root.shell.importFocus;
            const row = rowHeight;
            const top = focus <= 0 ? 0 : root.headerHeight + (focus - 1) * row;
            const bottom = focus < 0 ? 0 : Math.min(root.contentLength, root.headerHeight + (focus + 2) * row);
            target = Math.max(0, Math.min(Math.max(target, bottom - height), top, root.contentLength - height));
        }

        anchors.verticalCenter: parent.verticalCenter
        width: parent.width
        height: Math.min(parent.height, root.contentLength)
        clip: true
        interactive: false
        contentHeight: root.contentLength
        contentY: scroll
        onHeightChanged: followFocus()
        Component.onCompleted: followFocus()

        Item {
            id: header

            width: list.width
            height: button.height + (reason.visible ? reason.height : 0) + (manage.visible ? root.metrics.space2 + manage.height : 0) + root.metrics.space4 + section.height + root.metrics.space2

            PillButton {
                id: button

                minWidth: root.metrics.buttonStackWidth
                width: Math.min(implicitWidth, parent.width)
                metrics: root.metrics
                held: root.refusal !== ""
                focused: root.showsFocus && root.shell.importFocus < 0 && !root.shell.importStorageFocused
                //: %1 is the size of the games, such as "1.3 GB".
                text: root.shell.importSelected > 0 ? qsTr("Import %Ln games · %1", "", root.shell.importSelected).arg(Strings.size(root.shell.importSelectedBytes)) : qsTr("Import games")
            }

            UiText {
                id: reason

                anchors.top: button.bottom
                x: root.metrics.rowPadding
                visible: root.refusal !== ""
                metrics: root.metrics
                textStyle: UiText.Label
                color: Tokens.textSecondary
                text: root.refusal
            }

            MenuRow {
                id: manage

                anchors.top: reason.bottom
                anchors.topMargin: root.metrics.space2
                width: parent.width
                visible: root.shell.importManagesStorage
                metrics: root.metrics
                text: Strings.manageStorage
                opensPage: true
                focused: root.showsFocus && root.shell.importStorageFocused
            }

            UiText {
                id: section

                anchors.bottom: parent.bottom
                anchors.bottomMargin: root.metrics.space2
                x: root.metrics.rowPadding
                metrics: root.metrics
                textStyle: UiText.Caption
                color: Tokens.textTertiary
                text: qsTr("On the drive")
            }
        }

        Behavior on scroll {
            enabled: !Motion.reduced

            SpringAnimation {
                spring: Tokens.scrollSpring
                damping: Tokens.scrollDamping
            }
        }

        Repeater {
            model: list.rows

            delegate: MenuRow {
                id: row

                required property int index
                // Each row keeps its game while that shows.
                readonly property int game: list.firstRow + ((index - list.firstRow) % list.rows + list.rows) % list.rows
                // Read again when another scan replaces this one.
                readonly property int scan: root.shell.importScan
                readonly property var entry: root.entry(scan, game)

                y: root.headerHeight + game * height
                width: list.width
                height: list.rowHeight
                metrics: root.metrics
                leadingWidth: root.metrics.rowArt
                text: entry.text
                value: entry.value
                toggles: true
                on: root.shell.importIncluded[game] ?? false
                focused: root.showsFocus && game === root.shell.importFocus

                GameTile {
                    x: root.metrics.rowPadding
                    anchors.verticalCenter: parent.verticalCenter
                    width: root.metrics.rowArt
                    height: root.metrics.rowArt
                    radius: root.metrics.radiusSmall
                    metrics: root.metrics
                    name: row.text
                    cover: row.scan > 0 && root.shell.foundHasCover(row.game) ? `image://drive/${row.scan}/${row.game}` : ""
                    // A cover on a drive is read to fill this size, not to fit in it.
                    coverSize: width
                    showsTitle: false
                }
            }
        }
    }

    Rectangle {
        anchors.bottom: list.bottom
        width: parent.width
        height: root.metrics.hintFade
        visible: list.scroll + list.height < root.contentLength - 1
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Qt.alpha(Tokens.bgBase, 0)
            }
            GradientStop {
                position: 1
                color: Tokens.bgBase
            }
        }
    }

    ScrollIndicator {
        anchors.left: list.right
        anchors.leftMargin: root.metrics.space4
        y: list.y
        height: list.height
        metrics: root.metrics
        total: root.contentLength
        shown: list.height
        from: list.scroll
    }

    Connections {
        target: root.shell

        function onImportChanged() {
            list.followFocus();
        }
    }
}
