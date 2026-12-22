pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What can be done with one game, in a panel from the left over home.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property bool open
    // Whether no layer is over the panel, so that it shows its focus.
    required property bool showsFocus
    readonly property bool active: open && showsFocus
    readonly property int game: shell.optionsGame
    readonly property var title: shell.optionTitle

    function icon(entry) {
        switch (entry) {
        case Shell.DetailsOption:
            return "info";
        case Shell.CloseOption:
            return "x";
        case Shell.RemoveOption:
            return "trash";
        default:
            return "play";
        }
    }

    function label(entry) {
        switch (entry) {
        case Shell.DetailsOption:
            return qsTr("Game details");
        case Shell.CloseOption:
            return qsTr("Close game");
        case Shell.RemoveOption:
            return qsTr("Remove game");
        default:
            return game === shell.suspendedGame ? qsTr("Resume") : qsTr("Play");
        }
    }

    opacity: open ? 1 : 0
    visible: opacity > 0

    Behavior on opacity {
        NumberAnimation {
            duration: Tokens.durationBase
            easing.type: root.open ? Tokens.easingEnter : Tokens.easingExit
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Tokens.scrim
    }

    Rectangle {
        width: root.metrics.overlayPanelWidth
        height: parent.height
        x: root.open || root.shell.reducedMotion ? 0 : -root.metrics.panelSlide
        color: Tokens.bgOverlay

        Behavior on x {
            NumberAnimation {
                duration: Tokens.durationBase
                easing.type: root.open ? Tokens.easingEnter : Tokens.easingExit
            }
        }

        PanelGameHeader {
            id: header

            x: root.metrics.panelPaddingX
            y: root.metrics.panelPaddingY
            width: parent.width - 2 * x
            shell: root.shell
            metrics: root.metrics
            game: root.game
            captions: root.title.lastPlayed === undefined ? [qsTr("Never played")] : [qsTr("Played %1").arg(Strings.duration(root.title.playSeconds)), qsTr("Last played: %1").arg(WallClock.day(root.title.lastPlayed, WallClock.today))]
        }

        RowList {
            id: entries

            anchors.top: header.bottom
            anchors.topMargin: root.metrics.space5
            anchors.bottom: hints.top
            x: root.metrics.panelPaddingX
            width: parent.width - 2 * x
            metrics: root.metrics
            shell: root.shell
            focusIndex: root.shell.optionFocus
            // Closing the game or removing it stands apart.
            places: root.shell.optionEntries.map((entry, i) => {
                const y = i * metrics.rowHeight + ([Shell.CloseOption, Shell.RemoveOption].includes(entry) ? metrics.space4 : 0);
                return {
                    top: y,
                    stop: y
                };
            })
            endRoom: root.metrics.panelFade + root.metrics.space4
            transform: Nudge {
                id: nudge

                metrics: root.metrics
            }

            Repeater {
                model: root.shell.optionEntries

                delegate: MenuRow {
                    required property int index
                    required property int modelData

                    y: entries.places[index]?.top ?? 0
                    width: entries.width
                    metrics: root.metrics
                    text: root.label(modelData)
                    icon: root.icon(modelData)
                    opensPage: modelData === Shell.DetailsOption
                    focused: index === root.shell.optionFocus && root.showsFocus
                }
            }
        }

        HintBar {
            id: hints

            opacity: root.active ? 1 : 0
            x: root.metrics.panelPaddingX
            metrics: root.metrics
            buttonLabels: root.shell.buttonLabels
            hints: [
                {
                    button: HintBar.Back,
                    label: qsTr("Close")
                },
                {
                    button: HintBar.Accept,
                    label: qsTr("Choose")
                }
            ]
        }
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
