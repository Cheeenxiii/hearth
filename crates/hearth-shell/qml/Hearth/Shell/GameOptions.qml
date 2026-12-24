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
        case Shell.ButtonsOption:
            return "game-controller";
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
        case Shell.ButtonsOption:
            //: Where the buttons of a game are on the controller.
            return qsTr("Buttons");
        case Shell.CloseOption:
            return qsTr("Close game");
        case Shell.RemoveOption:
            return qsTr("Remove game");
        default:
            return game === shell.suspendedGame ? qsTr("Resume") : qsTr("Play");
        }
    }

    enabled: open
    opacity: open ? 1 : 0
    visible: opacity > 0

    Behavior on opacity {
        id: fade

        NumberAnimation {
            duration: fade.targetValue > 0 ? Tokens.durationBase : Tokens.durationLeave
            easing.type: fade.targetValue > 0 ? Tokens.easingEnter : Tokens.easingExit
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Tokens.scrim
    }

    Rectangle {
        width: root.metrics.overlayPanelWidth
        height: parent.height
        x: root.open || Motion.reduced ? 0 : -root.metrics.panelSlide
        color: Tokens.bgOverlay

        Behavior on x {
            enabled: !Motion.reduced

            SpringAnimation {
                spring: Tokens.panelSpring
                damping: Tokens.panelDamping
                epsilon: root.metrics.travelEpsilon
            }
        }

        // Behind the edge of the screen, for the spring to pass it.
        Rectangle {
            anchors.right: parent.left
            width: root.metrics.panelSlide
            height: parent.height
            color: parent.color
        }

        PanelGameHeader {
            id: header

            x: root.metrics.panelPaddingX
            y: root.metrics.panelPaddingY
            width: parent.width - 2 * x
            shell: root.shell
            metrics: root.metrics
            game: root.game
            captions: root.title.runs === false && root.game !== root.shell.suspendedGame ? [qsTr("Can't run on this console")] : root.title.lastPlayed === undefined ? [qsTr("Never played")] : [
                //: %1 is the total time a game has been played, such as "12 h 40 min".
                qsTr("Played %1").arg(Strings.duration(root.title.playSeconds)),
                //: %1 is a day, such as "Today" or "18 July 2026".
                qsTr("Last played: %1").arg(WallClock.day(root.title.lastPlayed, WallClock.today))
            ]
        }

        RowList {
            id: entries

            anchors.top: header.bottom
            anchors.topMargin: root.metrics.space5
            anchors.bottom: hints.top
            x: root.metrics.panelPaddingX
            width: parent.width - 2 * x
            metrics: root.metrics
            focusIndex: root.shell.optionFocus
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

                    // Closing the game or removing it stands apart.
                    gapAbove: modelData === Shell.CloseOption || modelData === Shell.RemoveOption ? root.metrics.space4 : 0
                    y: entries.places[index]?.top ?? 0
                    width: entries.width
                    metrics: root.metrics
                    text: root.label(modelData)
                    icon: root.icon(modelData)
                    opensPage: modelData === Shell.DetailsOption || modelData === Shell.ButtonsOption
                    focused: index === root.shell.optionFocus && root.showsFocus
                }
            }
        }

        HintBar {
            id: hints

            opacity: root.showsFocus ? 1 : 0
            x: root.metrics.panelPaddingX
            metrics: root.metrics
            buttonLabels: root.shell.buttonLabels
            confirmsRight: root.shell.confirmsRight
            hints: [
                {
                    button: HintBar.Back,
                    label: qsTr("Back")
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
