pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Where the buttons of one game are on the controller: a layout, then each
// button of the game's own console with the one that presses it.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the page has the focus, and its edges answer.
    required property bool active
    readonly property var buttons: shell.gameButtons
    readonly property bool onLayout: shell.buttonsFocus < 0
    readonly property var hints: [
        {
            button: HintBar.Back,
            label: qsTr("Back")
        },
        onLayout ? {
            button: HintBar.LeftRight,
            //: What left and right do on a setting: they go through its choices.
            label: qsTr("Adjust")
        } : {
            button: HintBar.Accept,
            label: qsTr("Choose")
        }
    ]

    function layoutName(layout) {
        switch (layout) {
        case Shell.OriginalGameLayout:
            return Strings.buttonLayout(Shell.OriginalLayout);
        case Shell.MatchingGameLayout:
            return Strings.buttonLayout(Shell.MatchingLabels);
        case Shell.CustomGameLayout:
            //: The layout of the buttons of a game: the player's own.
            return qsTr("Custom");
        default:
            //: The layout of the buttons of a game: the one chosen in Settings.
            return qsTr("Same as Settings");
        }
    }

    transform: Nudge {
        id: nudge

        metrics: root.metrics
    }

    RowList {
        id: rows

        x: root.metrics.marginX
        y: root.metrics.contentTop
        width: root.width / 2 - x
        height: description.y - root.metrics.space4 - y
        metrics: root.metrics
        shell: root.shell
        focusIndex: root.shell.buttonsFocus + 1
        // The buttons stand apart from the layout.
        places: Array.from({
            length: root.buttons.length + 1
        }, (_, i) => {
            const y = i * metrics.rowHeight + (i > 0 ? metrics.space4 : 0);
            return {
                top: y,
                stop: y
            };
        })

        MenuRow {
            width: rows.width
            metrics: root.metrics
            text: qsTr("Button layout")
            value: root.layoutName(root.shell.gameLayout)
            focused: root.onLayout && root.active
        }

        Repeater {
            model: root.buttons

            delegate: MenuRow {
                id: row

                required property int index
                required property var modelData

                y: rows.places[index + 1]?.top ?? 0
                width: rows.width
                metrics: root.metrics
                text: Strings.gameButton(modelData.mark)
                focused: index === root.shell.buttonsFocus && root.active

                ControllerGlyph {
                    anchors.right: parent.right
                    anchors.rightMargin: root.metrics.rowPadding
                    anchors.verticalCenter: parent.verticalCenter
                    place: row.modelData.place
                    buttonLabels: root.shell.buttonLabels
                    size: root.metrics.glyphSize
                    color: row.focused ? row.tint : Tokens.textSecondary
                }
            }
        }
    }

    UiText {
        id: description

        x: root.metrics.marginX + root.metrics.rowPadding
        y: root.height - root.metrics.descriptionBottom - height
        width: Math.min(root.metrics.readingWidth, root.width / 2 - x)
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: root.onLayout ? Strings.buttonLayouts : qsTr("Choose which button of your controller presses it in this game.")
    }

    GameArt {
        shell: root.shell
        metrics: root.metrics
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
