import QtQuick
import Hearth.Design
import Hearth.Shell

// Closing a game: to play another one, to change profile, or from its options
// or the HOME menu. The safe button comes first and is focused when it opens.
DialogTemplate {
    id: root

    // The Shell.Dialog this window shows, and the one it has now.
    required property int kind
    required property int dialog
    // 0 for the safe button, 1 for the other.
    required property int focusIndex
    readonly property int game: shell.sessionGame
    readonly property string gameName: game >= 0 ? shell.titleName(game) : ""
    // The game to play instead, over home; -1 for none.
    readonly property int target: shell.dialogTarget
    readonly property string confirmation: {
        switch (kind) {
        case Shell.SwitchDialog:
            //: A button: closes the open game, to play another.
            return qsTr("Close and play");
        case Shell.SwitchProfileDialog:
            //: A button: closes the open game, for another profile to play.
            return qsTr("Close and switch");
        default:
            return qsTr("Close");
        }
    }

    shown: dialog === kind
    hints: {
        const cancel = {
            button: HintBar.Back,
            label: qsTr("Cancel")
        };
        // A on Cancel reads the same as B.
        return focusIndex === 0 ? [cancel] : [cancel,
            {
                button: HintBar.Accept,
                label: confirmation
            }
        ];
    }

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        //: %1 is the title of the open game.
        title: qsTr("Close %1?").arg(root.gameName)
        subtitle: {
            switch (root.kind) {
            case Shell.SwitchDialog:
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
            GameArt {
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

        GameArt {
            width: root.metrics.dialogArt
            radius: root.metrics.radiusMedium
            metrics: root.metrics
            shell: root.shell
            game: root.game
        }
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Body
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: Strings.lostByClosing(root.shell.saveError, root.gameName)
    }

    // From the body's x across the content width, shared by the two buttons
    // (templates.md, T6).
    Row {
        id: buttons

        readonly property real buttonWidth: (width - spacing) / 2

        width: parent.width
        spacing: root.metrics.space3

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.focusIndex === 0
            text: qsTr("Cancel")
        }

        PillButton {
            width: buttons.buttonWidth
            metrics: root.metrics
            focused: root.focusIndex === 1
            text: root.confirmation
        }
    }
}
