pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// A page of Settings > Storage: what can be deleted, one row each with its
// size. The list scrolls by whole rows, the focused one with one row of
// context on each side.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property string title
    property string description: ""
    // Whether the page shows, and whether its focused row is drawn focused.
    required property bool open
    required property bool showsFocus
    required property int count
    // From the position of a row: its label, the key colour and the cover of
    // its game, its value, and whether A only tells why the row waits.
    required property var labelAt
    required property var hueAt
    property var coverAt: () => ""
    required property var valueAt
    required property var greyedAt

    readonly property real contentLength: count * metrics.rowHeight

    UiText {
        x: root.metrics.rowPadding
        metrics: root.metrics
        textStyle: UiText.Heading
        text: root.title
    }

    Flickable {
        id: list

        readonly property real rowHeight: root.metrics.rowHeight
        // Only the rows in view are drawn, however long the list.
        readonly property int firstShown: Math.floor(contentY / rowHeight)
        readonly property real endLimit: root.description !== "" ? footer.y - root.metrics.space4 : root.height
        property real scroll: 0

        function followFocus() {
            const focus = root.shell.storageFocus;
            if (!root.open || focus < 0)
                return;
            const top = Math.max(0, focus - 1) * rowHeight;
            const bottom = Math.min(root.count, focus + 2) * rowHeight;
            scroll = Math.max(0, Math.min(Math.max(scroll, bottom - height), top, root.contentLength - height));
        }

        y: root.metrics.headingLine + root.metrics.space4
        width: parent.width
        // Whole rows show at rest.
        height: Math.min(root.contentLength, Math.floor((endLimit - y) / rowHeight) * rowHeight)
        clip: true
        interactive: false
        contentHeight: root.contentLength
        contentY: scroll
        onHeightChanged: followFocus()

        Behavior on scroll {
            enabled: !root.shell.reducedMotion

            SpringAnimation {
                spring: Tokens.scrollSpring
                damping: Tokens.scrollDamping
            }
        }

        Repeater {
            id: rows

            model: Math.min(root.count, Math.ceil(list.height / list.rowHeight) + 1)

            delegate: MenuRow {
                id: row

                required property int index
                // A row keeps its place while it stays in view.
                readonly property int position: index + Math.ceil((list.firstShown - index) / rows.count) * rows.count

                y: position * list.rowHeight
                width: list.width
                visible: position >= 0 && position < root.count
                metrics: root.metrics
                leadingWidth: root.metrics.rowArt
                text: visible ? root.labelAt(position) : ""
                value: visible ? root.valueAt(position) : ""
                cycles: false
                greyed: visible && root.greyedAt(position)
                focused: root.open && root.showsFocus && position === root.shell.storageFocus

                GameTile {
                    x: root.metrics.rowPadding
                    anchors.verticalCenter: parent.verticalCenter
                    width: root.metrics.rowArt
                    height: root.metrics.rowArt
                    radius: root.metrics.radiusSmall
                    metrics: root.metrics
                    name: row.text
                    hue: row.visible ? root.hueAt(row.position) : -1
                    cover: row.visible ? root.coverAt(row.position) : ""
                    showsTitle: false
                }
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
        from: list.contentY
    }

    UiText {
        id: footer

        x: root.metrics.rowPadding
        y: parent.height - height
        width: Math.min(root.metrics.readingWidth, parent.width - 2 * x)
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: root.description
    }

    onOpenChanged: list.followFocus()
    onCountChanged: list.followFocus()

    Connections {
        target: root.shell

        function onStorageChanged() {
            list.followFocus();
        }
    }
}
