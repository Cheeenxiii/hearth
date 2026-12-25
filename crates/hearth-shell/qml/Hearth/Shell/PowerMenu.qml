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
        default:
            return qsTr("Power off");
        }
    }

    shown: here && shell.powerFocus >= 0
    active: shown && !shell.criticalInFront && !shell.lostDialogOverPowerMenu
    takesTouch: !shell.layersOverGame
    spacing: metrics.narrow ? metrics.space3 : metrics.space5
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

    NameInText {
        id: gameName

        metrics: root.metrics
        paragraph: closing
        text: root.game >= 0 ? root.shell.titleName(root.game) : ""
    }

    UiText {
        id: closing

        width: parent.width
        visible: root.game >= 0
        metrics: root.metrics
        textStyle: UiText.Label
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: {
            if (root.game < 0)
                return "";
            const name = gameName.elidedText;
            const lost = Strings.lostByClosing(root.shell.saveError, name, root.shell.titleIsApp(root.game));
            // A failed save names the game already.
            if (root.shell.saveError !== Shell.NoSaveError)
                return lost;
            //: %1 is the title of the open game or app.
            const closes = qsTr("Restarting or powering off closes %1.").arg(name);
            return lost === "" ? closes : closes + " " + lost;
        }
    }
}
