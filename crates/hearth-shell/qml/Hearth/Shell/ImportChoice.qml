pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The games found on a drive, each with a toggle, under the button that
// copies those chosen, then the programs that its recipes install, each with
// the caret of its page. The list scrolls by whole rows, the focused one with
// one row of context on each side.
Item {
    id: root

    required property Metrics metrics
    required property ShellController shell
    required property bool showsFocus

    readonly property string refusal: shell.importSelected === 0 ? qsTr("No game is included") : shell.importFits ? "" : qsTr("Not enough space")
    readonly property real headerHeight: header.height
    readonly property int games: shell.importFound
    readonly property int programs: shell.importPrograms.length
    readonly property int count: games + programs
    readonly property real programsHeight: programs > 0 ? programsHeader.height : 0
    readonly property real contentLength: headerHeight + programsHeight + count * ruler.implicitHeight

    // Once the heights it depends on have all changed.
    onContentLengthChanged: Qt.callLater(list.followFocus)

    // Where a row starts.
    function rowTop(row: int): real {
        return headerHeight + row * ruler.implicitHeight + (row >= games ? programsHeight : 0);
    }

    // What a row shows of a game found by a scan, or of a program after them.
    function entry(scan, index) {
        if (index >= games) {
            const program = index - games;
            return {
                text: scan > 0 ? shell.programTitle(program) : "",
                value: scan > 0 ? standing(program) : ""
            };
        }
        return {
            text: scan > 0 ? shell.foundTitle(index) : "",
            value: scan <= 0 ? "" : shell.foundOnConsole(index) ? qsTr("Already on the console") : !shell.foundRuns(index) ? qsTr("Can't run on this console") : Strings.size(shell.foundBytes(index))
        };
    }

    function standing(program: int): string {
        switch (shell.importPrograms[program]) {
        case Shell.ProgramUnderWay:
            //: The state of a program in the list of a drive: its installation has begun, or waits for its turn.
            return qsTr("Being added");
        case Shell.ProgramOnConsole:
            return qsTr("Already on the console");
        default:
            return Strings.size(shell.programBytes(program));
        }
    }

    MenuRuler {
        id: ruler

        width: parent.width
        metrics: root.metrics
        leadingWidth: root.metrics.rowArt
        toggles: root.games > 0
        opensPage: root.games === 0
        count: root.count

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
        readonly property int rows: Math.min(root.count, Math.ceil(height / rowHeight) + 1)
        readonly property int firstRow: Math.max(0, Math.min(root.count - rows, Math.floor((scroll - root.headerHeight - root.programsHeight) / rowHeight)))

        function followFocus() {
            const focus = root.shell.importFocus;
            const top = focus <= 0 ? 0 : root.rowTop(focus - 1);
            const bottom = focus < 0 ? 0 : Math.min(root.contentLength, root.rowTop(focus + 1) + rowHeight);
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
            visible: root.games > 0
            height: visible ? button.height + (reason.visible ? reason.height : 0) + (manage.visible ? root.metrics.space2 + manage.height : 0) + root.metrics.space4 + section.height + root.metrics.space2 : 0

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

        Item {
            id: programsHeader

            y: root.headerHeight + root.games * list.rowHeight
            width: list.width
            height: (root.games > 0 ? root.metrics.space4 : 0) + programsSection.height + root.metrics.space2
            visible: root.programs > 0

            UiText {
                id: programsSection

                anchors.bottom: parent.bottom
                anchors.bottomMargin: root.metrics.space2
                x: root.metrics.rowPadding
                metrics: root.metrics
                textStyle: UiText.Caption
                color: Tokens.textTertiary
                //: Over the games and apps that a USB drive brings and that are installed one by one.
                text: qsTr("Games and apps to install")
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
                // Each row keeps what it shows while that does: a game, or a
                // program after them.
                readonly property int place: list.firstRow + ((index - list.firstRow) % list.rows + list.rows) % list.rows
                // Read again when another scan replaces this one.
                readonly property int scan: root.shell.importScan
                readonly property int program: place - root.games
                readonly property var entry: root.entry(scan, place)

                y: root.rowTop(place)
                width: list.width
                height: list.rowHeight
                metrics: root.metrics
                leadingWidth: root.metrics.rowArt
                text: entry.text
                value: entry.value
                toggles: program < 0
                on: root.shell.importIncluded[place] ?? false
                opensPage: program >= 0
                focused: root.showsFocus && place === root.shell.importFocus

                GameTile {
                    x: root.metrics.rowPadding
                    anchors.verticalCenter: parent.verticalCenter
                    width: root.metrics.rowArt
                    height: root.metrics.rowArt
                    radius: root.metrics.radiusSmall
                    metrics: root.metrics
                    name: row.text
                    cover: {
                        if (row.scan <= 0)
                            return "";
                        if (row.program >= 0)
                            return root.shell.programCover(row.program);
                        return root.shell.foundCover(row.place);
                    }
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
