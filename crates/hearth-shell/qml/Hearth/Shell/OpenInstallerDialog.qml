pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Installing a game again, whose questions the player answers with a pointer, over the
// options of its transfer.
QuestionDialog {
    id: root

    readonly property int openGame: shell.sessionGame
    readonly property string openInstaller: shell.sessionInstaller.title ?? ""

    // What a button of the controller does to the pointer.
    component PointerButton: Row {
        id: line

        required property int place
        required property string use

        spacing: root.metrics.space3

        ControllerGlyph {
            anchors.verticalCenter: parent.verticalCenter
            place: line.place
            buttonLabels: root.shell.buttonLabels
            size: root.metrics.glyphSize
            color: Tokens.textPrimary
        }

        UiText {
            anchors.verticalCenter: parent.verticalCenter
            metrics: root.metrics
            text: line.use
        }
    }

    shown: shell.homeDialog === Shell.OpenInstallerDialog
    focusIndex: shell.homeDialogFocus
    confirmation: qsTr("Install")

    DialogHeader {
        width: parent.width
        metrics: root.metrics
        //: %1 is the title of a game.
        title: qsTr("Install %1?").arg(root.shell.optionTransfer.title ?? "")
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("It starts again from the beginning. Keep the USB drive connected. The left stick moves a pointer, and the menu, when you hold HOME, has a keyboard.")
    }

    Column {
        spacing: root.metrics.space3

        PointerButton {
            place: root.shell.confirmsRight ? Controller.RightButton : Controller.BottomButton
            //: What a button of the controller does to a pointer, as the left button of a mouse.
            use: qsTr("Click, or drag while held")
        }

        PointerButton {
            place: Controller.LeftButton
            //: What a button of the controller does to a pointer, as the right button of a mouse.
            use: qsTr("Right click")
        }
    }

    UiText {
        width: parent.width
        visible: text !== ""
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: {
            if (root.openInstaller !== "")
                //: %1 is the title of a game being installed.
                return qsTr("The installation of %1 stops first.").arg(root.openInstaller);
            if (root.openGame < 0)
                return "";
            const name = root.shell.titleName(root.openGame);
            const lost = Strings.lostByClosing(root.shell.saveError, name, root.shell.titleIsApp(root.openGame));
            //: %1 is the title of the open game or app.
            return (qsTr("%1 closes first.").arg(name) + " " + lost).trim();
        }
    }
}
