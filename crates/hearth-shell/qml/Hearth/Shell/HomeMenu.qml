pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The HOME menu, a panel from the right over any screen. The compositor
// dims what is under it; the window is transparent elsewhere.
Item {
    id: root

    required property ShellController shell
    // Set by the host when it maps the window, and cleared when the menu
    // must go; the panel then slides out and `dismissed` follows.
    property bool mapped: false
    // Whether no layer is over the menu, so that it shows its focus.
    readonly property bool showsFocus: shell.menuDialog === Shell.NoDialog && shell.powerFocus < 0
    readonly property bool takesFocus: shell.screen === Shell.HomeMenu && showsFocus
    readonly property int focusedEntry: shell.menuFocus >= 0 ? shell.menuEntries[shell.menuFocus] : -1
    readonly property int game: shell.suspendedGame
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""

    signal dismissed

    function icon(entry) {
        switch (entry) {
        case Shell.Resume:
            return "play";
        case Shell.ReturnHome:
            return "house";
        case Shell.CloseGame:
            return "x";
        case Shell.VolumeRow:
            return shell.muted || shell.volume <= 0 ? "speaker-x" : "speaker-high";
        case Shell.ScreenRow:
            return "monitor";
        case Shell.BrightnessRow:
            return "sun";
        case Shell.SleepEntry:
            return "moon";
        case Shell.PowerEntry:
            return "power";
        default:
            return "";
        }
    }

    function label(entry) {
        switch (entry) {
        case Shell.Resume:
            return qsTr("Resume");
        case Shell.ReturnHome:
            //: The console's first screen.
            return qsTr("Home");
        case Shell.CloseGame:
            return qsTr("Close game");
        case Shell.ScreenRow:
            //: Which screens are on.
            return qsTr("Screen");
        case Shell.SleepEntry:
            //: Puts the console to sleep.
            return qsTr("Sleep");
        case Shell.PowerEntry:
            //: Opens the menu to restart or power off.
            return qsTr("Power");
        default:
            return "";
        }
    }

    function isLevel(entry) {
        return entry === Shell.VolumeRow || entry === Shell.BrightnessRow;
    }

    function level(entry) {
        return entry === Shell.VolumeRow ? shell.volume : shell.brightness;
    }

    // The game and Home, then the levels and the screen, then the ways to
    // stop the console.
    function group(entry) {
        switch (entry) {
        case Shell.VolumeRow:
        case Shell.ScreenRow:
        case Shell.BrightnessRow:
            return 1;
        case Shell.SleepEntry:
        case Shell.PowerEntry:
            return 2;
        default:
            return 0;
        }
    }

    function hints() {
        const adjust = {
            button: HintBar.LeftRight,
            //: What left and right do on the volume.
            label: qsTr("Adjust")
        };
        const adjusts = isLevel(focusedEntry) && level(focusedEntry) >= 0;
        if (shell.requestPending)
            return adjusts ? [adjust] : [];
        const close = {
            button: HintBar.Back,
            //: What a button does: closes the menu.
            label: qsTr("Close")
        };
        if (adjusts || focusedEntry === Shell.ScreenRow)
            return [close, adjust];
        if (focusedEntry < 0 || isLevel(focusedEntry))
            return [close];
        return [close,
            {
                button: HintBar.Accept,
                label: qsTr("Choose")
            }
        ];
    }

    onDismissed: entries.scroll = 0

    Metrics {
        id: metrics

        viewHeight: root.height
        uiScale: root.shell.uiScale
    }

    Rectangle {
        id: panel

        width: metrics.overlayPanelWidth
        height: parent.height
        anchors.right: parent.right
        anchors.rightMargin: root.mapped ? 0 : -metrics.panelSlide
        opacity: root.mapped ? 1 : 0
        color: Tokens.bgOverlay

        Behavior on anchors.rightMargin {
            NumberAnimation {
                duration: Tokens.durationBase
                easing.type: root.mapped ? Tokens.easingEnter : Tokens.easingExit
            }
        }
        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationBase
                easing.type: root.mapped ? Tokens.easingEnter : Tokens.easingExit
                onRunningChanged: {
                    if (!running && !root.mapped)
                        root.dismissed();
                }
            }
        }

        // The entries, which alone scroll, by whole rows.
        Flickable {
            id: entries

            // Where each entry starts, the groups apart.
            readonly property var tops: {
                const list = root.shell.menuEntries;
                let y = 0;
                return list.map((entry, i) => {
                    if (i > 0)
                        y += metrics.rowHeight + (root.group(entry) !== root.group(list[i - 1]) ? metrics.space4 : 0);
                    return y;
                });
            }
            // Under the last entry, so that it stays clear of the hints.
            readonly property real endRoom: metrics.panelFade + metrics.space4
            property real scroll: 0

            // The focused entry keeps one row of context on each side.
            function followFocus() {
                const focus = root.shell.menuFocus;
                if (focus < 0)
                    return;
                const last = tops.length - 1;
                const above = tops[Math.max(0, focus - 1)];
                const below = focus < last ? tops[focus + 1] + metrics.rowHeight : tops[last] + metrics.rowHeight + endRoom;
                let target = scroll;
                if (below - height > target)
                    target = tops.find(top => top >= below - height) ?? tops[last];
                scroll = Math.min(target, above);
            }

            onTopsChanged: followFocus()
            onHeightChanged: followFocus()

            anchors.left: parent.left
            anchors.right: parent.right
            anchors.leftMargin: metrics.panelPaddingX
            anchors.rightMargin: metrics.panelPaddingX
            anchors.top: header.bottom
            anchors.bottom: bottomRow.top
            clip: true
            interactive: false
            contentHeight: tops.length > 0 ? tops[tops.length - 1] + metrics.rowHeight + endRoom : 0
            contentY: scroll
            transform: Nudge {
                id: nudge

                metrics: metrics
            }

            Behavior on scroll {
                SpringAnimation {
                    spring: Tokens.scrollSpring
                    damping: Tokens.scrollDamping
                }
            }

            Connections {
                target: root.shell

                function onMenuFocusChanged() {
                    entries.followFocus();
                }
            }

            Repeater {
                model: root.shell.menuEntries

                delegate: Item {
                    id: entry

                    required property int index
                    required property int modelData
                    readonly property bool isLevel: root.isLevel(modelData)
                    readonly property bool focused: index === root.shell.menuFocus && root.showsFocus

                    y: entries.tops[index] ?? 0
                    width: entries.width
                    height: metrics.rowHeight

                    MenuRow {
                        visible: !entry.isLevel
                        width: parent.width
                        metrics: metrics
                        text: root.label(entry.modelData)
                        icon: root.icon(entry.modelData)
                        value: entry.modelData === Shell.ScreenRow ? Strings.displayMode(root.shell.screenChoice) : ""
                        held: root.shell.requestPending
                        focused: entry.focused
                    }

                    LevelRow {
                        visible: entry.isLevel
                        width: parent.width
                        metrics: metrics
                        icon: root.icon(entry.modelData)
                        level: root.level(entry.modelData)
                        muted: entry.modelData === Shell.VolumeRow && root.shell.muted
                        focused: entry.focused
                    }
                }
            }
        }

        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: header.bottom
            height: metrics.panelFade
            opacity: Math.min(1, entries.contentY / height)
            gradient: Gradient {
                GradientStop {
                    position: 0
                    color: Tokens.bgOverlay
                }
                GradientStop {
                    position: 1
                    color: Qt.alpha(Tokens.bgOverlay, 0)
                }
            }
        }

        // The status bar's right group, where the status bar shows it, then
        // the open game.
        Column {
            id: header

            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.leftMargin: metrics.panelPaddingX
            anchors.rightMargin: metrics.panelPaddingX
            anchors.topMargin: metrics.marginTop
            bottomPadding: metrics.space5
            spacing: metrics.space5

            Item {
                width: parent.width
                height: metrics.statusBarHeight

                Clock {
                    anchors.right: parent.right
                    anchors.rightMargin: metrics.marginX - metrics.panelPaddingX
                    anchors.verticalCenter: parent.verticalCenter
                    metrics: metrics
                }
            }

            Row {
                visible: root.game >= 0
                spacing: metrics.space4

                GameTile {
                    width: metrics.panelArt
                    height: metrics.panelArt
                    metrics: metrics
                    name: root.gameName
                    hue: root.game >= 0 ? root.shell.titleHue(root.game) : 0
                    cover: root.game >= 0 ? root.shell.titleCover(root.game) : ""
                    showsTitle: false
                }

                Column {
                    anchors.verticalCenter: parent.verticalCenter
                    width: header.width - metrics.panelArt - parent.spacing

                    Item {
                        width: parent.width
                        height: title.lineCount * metrics.headingLine

                        UiText {
                            id: title

                            anchors.verticalCenter: parent.verticalCenter
                            width: parent.width
                            metrics: metrics
                            textStyle: UiText.Heading
                            wrapMode: Text.Wrap
                            maximumLineCount: 2
                            elide: Text.ElideRight
                            text: root.gameName
                        }
                    }

                    UiText {
                        height: metrics.captionLine
                        metrics: metrics
                        textStyle: UiText.Caption
                        color: Tokens.textSecondary
                        //: %1 is the total time a game has been played, such as "12 h 40 min".
                        text: qsTr("Played %1").arg(Strings.duration(root.shell.playedSeconds))
                    }

                    UiText {
                        height: metrics.captionLine
                        metrics: metrics
                        textStyle: UiText.Caption
                        color: Tokens.textSecondary
                        //: %1 is how long a game has been played since it started, such as "47 min".
                        text: qsTr("Session %1").arg(Strings.duration(root.shell.sessionSeconds))
                    }
                }
            }
        }

        Item {
            id: bottomRow

            anchors.left: parent.left
            anchors.leftMargin: metrics.panelPaddingX
            anchors.bottom: parent.bottom
            anchors.bottomMargin: metrics.marginBottom
            height: metrics.labelLine

            DisplayModeIcon {
                anchors.verticalCenter: parent.verticalCenter
                metrics: metrics
                mode: root.shell.displayMode
            }
        }

        HintBar {
            visible: root.takesFocus
            anchors.right: parent.right
            anchors.rightMargin: metrics.panelPaddingX
            metrics: metrics
            buttonLabels: root.shell.buttonLabels
            hints: root.hints()
        }
    }

    ConfirmDialog {
        shell: root.shell
        metrics: metrics
        kind: Shell.CloseDialog
        panelWidth: metrics.overlayPanelWidth
        dialog: root.shell.menuDialog
        focusIndex: root.shell.menuDialogFocus
        active: root.shell.screen === Shell.HomeMenu && root.shell.powerFocus < 0
    }

    PowerMenu {
        shell: root.shell
        metrics: metrics
        panelWidth: metrics.overlayPanelWidth
        here: root.shell.screen === Shell.HomeMenu
    }

    Connections {
        target: root.shell
        enabled: root.takesFocus

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
