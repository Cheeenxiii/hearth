pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The pictures a player chooses from, a tab for each collection. The tabs
// beside the one that shows are ready before the player goes there.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused picture is drawn focused.
    required property bool showsFocus

    readonly property int columns: metrics.avatarColumns(width)
    readonly property real tile: metrics.avatarTileWidth(width)
    readonly property real step: tile + metrics.avatarGap
    readonly property int shownRows: Math.floor((metrics.contentBottom - metrics.tabbedContentTop + metrics.avatarGap) / step)

    function tabLabel(collection) {
        switch (collection) {
        case "cubes":
            //: A tab of pictures of players: animals made of cubes.
            return qsTr("Cubes");
        case "people":
            //: A tab of pictures of players: drawn faces of children and adults.
            return qsTr("People");
        case "cuddly":
            //: A tab of pictures of players: drawn bears, cats and dogs that look like soft toys.
            return qsTr("Cuddly");
        case "birds-and-cats":
            //: A tab of pictures of players.
            return qsTr("Birds and cats");
        case "round-animals":
            //: A tab of pictures of players: heads of animals, drawn as round shapes.
            return qsTr("Round animals");
        case "emoji":
            //: A tab of pictures of players.
            return qsTr("Emoji");
        case "prints":
            //: A tab of pictures of players: animals of old Japanese prints.
            return qsTr("Prints");
        default:
            return "";
        }
    }

    onColumnsChanged: shell.setAvatarColumns(columns)
    Component.onCompleted: shell.setAvatarColumns(columns)

    Tabs {
        x: root.metrics.marginX
        y: root.metrics.tabBarTop
        width: parent.width - 2 * x
        shell: root.shell
        metrics: root.metrics
        labels: root.shell.avatarTabs.map(root.tabLabel)
        current: root.shell.avatarTab
    }

    Repeater {
        model: root.shell.avatarTabs.length

        delegate: Loader {
            id: page

            required property int index
            readonly property bool current: index === root.shell.avatarTab

            anchors.fill: parent
            active: root.visible && Math.abs(index - root.shell.avatarTab) <= 1
            // The tab that shows never waits.
            asynchronous: !current
            visible: current

            // The pictures of the tab. When they do not all fit they scroll by
            // whole rows, the focused one with a row of context on each side.
            sourceComponent: Item {
                id: pictures

                readonly property list<string> names: root.shell.avatarsOf(page.index)
                readonly property int rows: Math.ceil(names.length / root.columns)
                readonly property int lastFirst: Math.max(0, rows - root.shownRows)
                // Whether the tab showed when the focus last changed.
                property bool shown: false
                // The first row in view. In rows: while the window has no size yet, a
                // step has none either, and an animation would not leave that value.
                property int first: 0
                property real scroll: 0

                // Scrolls to the focused picture, at once in a tab that comes to show.
                function followFocus() {
                    const current = root.shell.avatarTab === page.index;
                    glide.enabled = current && shown && !Motion.reduced;
                    shown = current;
                    const row = current ? Math.floor(root.shell.avatarFocus / root.columns) : 0;
                    const target = Math.min(Math.max(first, row + 2 - root.shownRows), row - 1);
                    first = Math.max(0, Math.min(target, lastFirst));
                    scroll = first;
                }

                onLastFirstChanged: followFocus()
                Component.onCompleted: followFocus()

                Connections {
                    target: root.shell

                    function onProfilesChanged() {
                        pictures.followFocus();
                    }
                }

                Behavior on scroll {
                    id: glide

                    SpringAnimation {
                        spring: Tokens.scrollSpring
                        damping: Tokens.scrollDamping
                        epsilon: 0.001
                    }
                }

                Item {
                    id: viewport

                    y: root.metrics.tabbedContentTop - topFade.height
                    width: parent.width
                    height: root.metrics.contentBottom - y
                    clip: true

                    Grid {
                        x: root.metrics.marginX
                        y: topFade.height - pictures.scroll * root.step
                        columns: root.columns
                        spacing: root.metrics.avatarGap

                        Repeater {
                            model: pictures.names

                            delegate: Avatar {
                                id: disc

                                required property int index
                                required property string modelData

                                width: root.tile
                                metrics: root.metrics
                                picture: root.shell.avatarSource(modelData)
                                marked: modelData === root.shell.avatarMarked
                                focused: root.showsFocus && index === root.shell.avatarFocus
                                transform: Lift {
                                    target: disc
                                    focused: disc.focused
                                    focusScale: Tokens.tileFocusScale
                                }
                            }
                        }
                    }

                    Fade {
                        id: topFade

                        height: root.metrics.space4
                        opacity: Math.min(1, pictures.scroll * root.step / height)
                    }

                    Fade {
                        anchors.bottom: parent.bottom
                        height: root.metrics.hintFade
                        rotation: 180
                        opacity: Math.min(1, (pictures.lastFirst - pictures.scroll) * root.step / height)
                    }
                }

                ScrollIndicator {
                    x: parent.width - root.metrics.marginX + root.metrics.space4
                    y: root.metrics.tabbedContentTop
                    height: root.metrics.contentBottom - y
                    metrics: root.metrics
                    total: pictures.rows
                    shown: root.shownRows
                    from: pictures.scroll
                }
            }
        }
    }

    // From the background, at its top, to what scrolls under it.
    component Fade: Rectangle {
        width: parent.width
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Tokens.bgBase
            }
            GradientStop {
                position: 1
                color: Qt.alpha(Tokens.bgBase, 0)
            }
        }
    }
}
