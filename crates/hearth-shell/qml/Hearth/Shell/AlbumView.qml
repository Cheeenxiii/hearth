pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The pictures taken in games, as a grid under the status bar, the newest first,
// with the game and the time of the focused one on the line of the hints.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused tile is drawn focused.
    required property bool showsFocus
    // The left edge of the hints, whose line the title is on.
    required property real hintsLeft
    // Whether the page has the focus, and its edges answer.
    property bool active: false

    readonly property int pictures: shell.albumPictures
    readonly property bool unreadable: shell.albumState === Shell.AlbumUnreadable
    readonly property int columns: metrics.captureColumns(width)
    readonly property real tile: metrics.captureTileWidth(width)
    readonly property real tileHeight: tile * 9 / 16
    readonly property real cellWidth: tile + metrics.libraryGap
    readonly property real cellHeight: tileHeight + metrics.libraryGap
    // The focus ring stays inside the clipped grid, around a tile grown.
    readonly property real ringRoom: (metrics.focusGap + metrics.focusRingWidth) * Tokens.tileFocusScale + tile * (Tokens.tileFocusScale - 1) / 2
    // From the top of the first row to the bottom of the last, with the room
    // for their rings.
    readonly property real gridLength: Math.ceil(pictures / columns) * cellHeight - metrics.libraryGap + 2 * ringRoom
    readonly property real lastScroll: Math.max(0, gridLength - grid.height)
    readonly property int rows: Math.max(1, Math.floor((grid.height - 2 * ringRoom + metrics.libraryGap) / cellHeight))
    // What the album says of a picture may change with its contents.
    readonly property int revision: shell.albumRevision
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: shell.albumSelecting ? Strings.cancel : qsTr("Back")
        };
        if (unreadable)
            return [back,
                {
                    button: HintBar.Accept,
                    label: stage.action
                }
            ];
        if (pictures === 0)
            return [back];
        const options = {
            button: HintBar.Menu,
            label: qsTr("Options")
        };
        const accept = {
            button: HintBar.Accept,
            label: !shell.albumSelecting ? qsTr("Open") : shell.albumPicked[shell.albumFocus] ? qsTr("Unselect") : qsTr("Select")
        };
        return shell.albumSelecting && !shell.albumPicked.includes(true) ? [back, accept] : [options, back, accept];
    }

    // The focused row stays fully visible, with part of the next row
    // showing below it when there is one.
    function followFocus() {
        // Not laid out yet.
        if (columns < 1)
            return;
        const top = Math.floor(shell.albumFocus / columns) * cellHeight;
        const bottom = top + tileHeight + 2 * ringRoom;
        const peek = metrics.libraryGap + tileHeight / 2;
        let target = grid.scroll;
        if (bottom + peek - target > grid.height)
            target = bottom + peek - grid.height;
        if (top - target < 0)
            target = top;
        grid.scroll = Math.min(target, lastScroll);
    }

    function layOut() {
        shell.setAlbumLayout(columns, rows);
    }

    onLastScrollChanged: Qt.callLater(followFocus)
    onColumnsChanged: layOut()
    onRowsChanged: layOut()
    Component.onCompleted: layOut()

    Connections {
        target: root.shell

        function onAlbumChanged() {
            root.followFocus();
        }

        function onBoundaryReached(direction) {
            if (root.active && !stage.visible)
                nudge.play(direction);
        }
    }

    // One more or one less at the end when their number changes: a tile that
    // stays takes its next picture from the one beside it, already read.
    ListModel {
        id: slots

        readonly property int wanted: root.pictures

        function fill() {
            while (count < wanted)
                append({});
            if (count > wanted)
                remove(wanted, count - wanted);
        }

        onWantedChanged: fill()
        Component.onCompleted: fill()
    }

    GridView {
        id: grid

        property real scroll: 0

        y: root.metrics.contentTop - root.ringRoom
        height: root.metrics.contentBottom - y
        anchors.left: parent.left
        anchors.leftMargin: root.metrics.marginX - root.ringRoom
        width: root.columns * root.cellWidth + 2 * root.ringRoom
        leftMargin: root.ringRoom
        topMargin: root.ringRoom
        bottomMargin: root.ringRoom - root.metrics.libraryGap
        clip: true
        interactive: false
        model: slots
        cellWidth: root.cellWidth
        cellHeight: root.cellHeight
        currentIndex: root.shell.albumFocus
        highlightFollowsCurrentItem: false
        contentY: scroll - topMargin
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }

        Behavior on scroll {
            enabled: !Motion.reduced

            SpringAnimation {
                spring: Tokens.scrollSpring
                damping: Tokens.scrollDamping
            }
        }

        delegate: Item {
            id: cell

            required property int index

            z: tile.focused ? 1 : 0
            width: root.cellWidth
            height: root.cellHeight

            CaptureTile {
                id: tile

                width: root.tile
                height: root.tileHeight
                metrics: root.metrics
                picture: {
                    void root.revision;
                    return root.shell.albumThumbnail(cell.index);
                }
                picking: root.shell.albumSelecting
                picked: root.shell.albumPicked[cell.index] ?? false
                focused: root.showsFocus && cell.index === root.shell.albumFocus
                transform: Lift {
                    target: tile
                    focused: tile.focused
                    focusScale: Tokens.tileFocusScale
                }
            }
        }
    }

    Rectangle {
        anchors.bottom: grid.bottom
        width: parent.width
        height: root.metrics.hintFade
        visible: grid.scroll < root.lastScroll - 1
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
        x: root.width - root.metrics.marginX + root.metrics.space4
        y: grid.y
        height: grid.height
        metrics: root.metrics
        total: root.gridLength
        shown: grid.height
        from: grid.scroll
    }

    // On the line of the title, since the hints have no room for a fourth.
    Row {
        visible: root.pictures > 0 && !root.shell.albumSelecting && root.shell.buttonLabels !== Controller.Remote
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        y: root.metrics.marginTop + (root.metrics.statusBarHeight - height) / 2
        spacing: root.metrics.hintGlyphGap

        ControllerGlyph {
            place: Controller.TopButton
            buttonLabels: root.shell.buttonLabels
            size: root.metrics.glyphSize
            color: Tokens.textPrimary
        }

        UiText {
            anchors.verticalCenter: parent.verticalCenter
            metrics: root.metrics
            textStyle: UiText.Label
            //: What a button does: starts choosing several pictures.
            text: qsTr("Select")
        }
    }

    Row {
        id: about

        readonly property real room: root.hintsLeft - root.metrics.space5 - x

        visible: root.pictures > 0
        x: root.metrics.marginX
        y: root.height - root.metrics.marginBottom - (root.metrics.glyphSize + height) / 2
        spacing: name.text !== "" ? root.metrics.space5 : 0

        UiText {
            id: name

            width: Math.min(implicitWidth, about.room - about.spacing - moment.width)
            metrics: root.metrics
            textStyle: UiText.Label
            elide: Text.ElideRight
            text: {
                void root.revision;
                return root.shell.albumTitle(root.shell.albumFocus);
            }
        }

        UiText {
            id: moment

            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.textTertiary
            text: {
                void root.revision;
                return root.pictures > 0 ? Strings.moment(root.shell.albumMoment(root.shell.albumFocus)) : "";
            }
        }
    }

    Spinner {
        anchors.centerIn: parent
        visible: root.shell.albumState === Shell.AlbumReadingSlowly
        metrics: root.metrics
    }

    StageTemplate {
        id: stage

        anchors.fill: parent
        visible: root.unreadable || root.shell.albumState === Shell.AlbumRead && root.pictures === 0
        shell: root.shell
        metrics: root.metrics
        active: root.active && visible
        icon: "images"
        title: root.unreadable ? qsTr("The album can't be read") : qsTr("No pictures yet")
        //: R1 is the button above the right trigger of a controller.
        body: root.unreadable ? "" : qsTr("While you play, press the capture button of the controller, press R1 while holding HOME, or hold HOME and choose “Take a picture”.")
        action: root.unreadable ? qsTr("Try again") : ""
        actionFocused: root.showsFocus
    }
}
