import QtQuick
import Hearth.Design
import Hearth.Shell

// Confirms the factory reset, and holds its buttons until the console restarts.
DialogTemplate {
    id: root

    // The Shell.Dialog of the window.
    required property int dialog
    // 0 for Cancel, 1 for Erase.
    required property int focusIndex
    readonly property string loss: {
        const games = shell.libraryGames;
        const apps = shell.libraryApps;
        if (games > 0 && apps > 0)
            //: %Ln counts the games and the apps on the console together.
            return qsTr("%Ln games and apps, the settings and every profile with its saves and data will be erased. This can't be undone.", "", games + apps);
        if (apps > 0)
            //: %Ln is the number of apps on the console.
            return qsTr("%Ln apps, the settings and every profile with its data will be erased. This can't be undone.", "", apps);
        if (games === 0)
            return qsTr("Profiles, saves and settings will be erased. This can't be undone.");
        //: %Ln is the number of games on the console.
        return qsTr("%Ln games, the settings and every profile with its saves will be erased. This can't be undone.", "", games);
    }

    shown: dialog === Shell.EraseDialog
    hints: {
        if (shell.requestPending)
            return [];
        const leave = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return focusIndex === 0 ? [leave] : [leave,
            {
                button: HintBar.Accept,
                label: qsTr("Erase")
            }
        ];
    }

    Column {
        width: parent.width
        spacing: root.metrics.space3

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Title
            wrapMode: Text.Wrap
            text: qsTr("Erase everything?")
        }

        UiText {
            width: parent.width
            metrics: root.metrics
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
            text: root.loss
        }
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [qsTr("Cancel"), qsTr("Erase")]
        focusIndex: root.active ? root.focusIndex : -1
        held: root.shell.requestPending
        lastHeld: root.shell.writing
    }
}
