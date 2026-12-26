pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Sleep, restart and power off, over the screen or quick access it opened
// from.
DialogTemplate {
    id: root

    // Whether this window is the one the menu opens in.
    required property bool here
    readonly property int game: shell.suspendedGame

    function icon(row) {
        switch (row) {
        case Shell.Sleep:
            return "moon";
        case Shell.Restart:
            return "arrow-clockwise";
        case Shell.HomeRow:
            return "house";
        default:
            return "power";
        }
    }

    function label(row) {
        switch (row) {
        case Shell.Sleep:
            //: Puts the console to sleep.
            return qsTr("Sleep");
        case Shell.Restart:
            return qsTr("Restart");
        case Shell.HomeRow:
            //: Goes back to the home screen.
            return qsTr("Home");
        default:
            return qsTr("Power off");
        }
    }

    // Of what the open game loses. Short, since four rows leave it two lines at the
    // largest interface size.
    function warning() {
        switch (shell.saveError) {
        case Shell.StorageFull:
            return qsTr("Storage is full: restarting or powering off loses what the game couldn't save.");
        case Shell.OtherSaveError:
            return qsTr("Restarting or powering off closes the game and loses what it couldn't save.");
        default:
            return qsTr("Restarting or powering off closes the game. Progress since its last save will be lost.");
        }
    }

    shown: here && shell.powerFocus >= 0
    active: shown && !shell.criticalInFront && !shell.lostDialogOverPowerMenu
    takesTouch: shell.systemLayersTakeTouch
    hints: shell.requestPending ? [] : [
        {
            button: HintBar.Back,
            label: qsTr("Back")
        },
        {
            button: HintBar.Accept,
            label: qsTr("Choose")
        }
    ]

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        //: The title of the menu to sleep, restart or power off.
        text: qsTr("Power")
    }

    Column {
        id: rows

        width: parent.width

        Repeater {
            model: root.shell.powerRows

            delegate: MenuRow {
                id: row

                required property int index
                required property int modelData

                width: rows.width
                metrics: root.metrics
                text: root.label(modelData)
                icon: root.icon(modelData)
                held: root.shell.requestPending
                focused: index === root.shell.powerFocus
                touched: tap.pressed

                Tap {
                    id: tap

                    metrics: root.metrics
                    enabled: root.takesTouch && root.active
                    onTapped: point => root.shell.touchTapped(point.id, Shell.PowerRows, row.index)
                }
            }
        }
    }

    UiText {
        width: parent.width
        visible: root.game >= 0
        metrics: root.metrics
        textStyle: UiText.Label
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: root.warning()
    }
}
