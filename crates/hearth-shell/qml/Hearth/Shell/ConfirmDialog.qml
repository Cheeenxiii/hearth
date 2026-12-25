import QtQuick
import Hearth.Design
import Hearth.Shell

// Closing a game or an app: to open another one, to change profile, or from its options
// or quick access.
QuestionDialog {
    id: root

    // The Shell.Dialog this window shows, and the one it has now.
    required property int kind
    required property int dialog
    readonly property int game: shell.sessionGame
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""
    readonly property bool app: shell.titleIsApp(game)
    // The game to play instead, over home; -1 for none.
    readonly property int target: shell.dialogTarget
    readonly property bool opensApp: shell.titleIsApp(target)

    shown: dialog === kind
    confirmation: {
        switch (kind) {
        case Shell.SwitchDialog:
            if (opensApp)
                //: A button: closes the open game or app, to open another app.
                return qsTr("Close and open");
            //: A button: closes the open game, to play another.
            return qsTr("Close and play");
        case Shell.SwitchProfileDialog:
            //: A button: closes the open game, for another profile to play.
            return qsTr("Close and switch");
        default:
            if (app)
                //: A button: closes the open app.
                return qsTr("Close app");
            //: A button: closes the open game.
            return qsTr("Close game");
        }
    }

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        //: %1 is the title of the open game.
        title: qsTr("Close %1?").arg(root.gameName)
        subtitle: {
            switch (root.kind) {
            case Shell.SwitchDialog:
                if (root.opensApp)
                    //: Why the open game or app must close: %1 is the title of the app to open.
                    return qsTr("To open %1").arg(root.shell.titleName(root.target));
                //: Why the open game must close: %1 is the title of the other game.
                return qsTr("To play %1").arg(root.target >= 0 ? root.shell.titleName(root.target) : "");
            case Shell.SwitchProfileDialog:
                //: Why the open game must close: %1 is the name of the profile that plays from now on.
                return qsTr("To switch to %1").arg(Strings.profileName(root.shell.chosenProfile));
            default:
                return "";
            }
        }
        subtitlePicture: [
            GamePicture {
                visible: root.kind === Shell.SwitchDialog
                width: root.metrics.rowArt
                radius: root.metrics.radiusSmall
                metrics: root.metrics
                shell: root.shell
                game: root.target
            },
            Avatar {
                visible: root.kind === Shell.SwitchProfileDialog
                width: root.metrics.rowArt
                metrics: root.metrics
                picture: root.shell.avatarSource(root.shell.chosenProfile.avatar)
            }
        ]

        GamePicture {
            width: root.metrics.dialogArt
            radius: root.metrics.radiusMedium
            metrics: root.metrics
            shell: root.shell
            game: root.game
        }
    }

    NameInText {
        id: nameInText

        metrics: root.metrics
        paragraph: lost
        text: root.gameName
    }

    UiText {
        id: lost

        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Body
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        visible: text !== ""
        text: Strings.lostByClosing(root.shell.saveError, nameInText.elidedText, root.app)
    }
}
