import QtQuick
import Hearth.Design
import Hearth.Shell

// Installing a program from a USB drive when the console has it already, or its
// saves, over the page of its recipe.
QuestionDialog {
    id: root

    readonly property var recipe: shell.recipe
    readonly property string title: recipe.title ?? ""

    shown: shell.homeDialog === Shell.ReplaceProgramDialog
    focusIndex: shell.homeDialogFocus
    //: A button: installs a newer version of a program, in place of the one on the console.
    confirmation: recipe.updates ? qsTr("Update") : qsTr("Install")

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        text: {
            //: %1 is the title of a game or an app.
            if (root.recipe.updates)
                return qsTr("Update %1?").arg(root.title);
            //: %1 is the title of a game or an app.
            return qsTr("Install %1?").arg(root.title);
        }
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: {
            if (!root.recipe.installed)
                return root.recipe.app ? qsTr("The console kept its data from before. What this drive installs will have it.") : qsTr("The console kept its saves from before. What this drive installs will have them.");
            const replaced = root.recipe.older ? qsTr("This version is older than the one on the console, and takes its place.") : qsTr("It takes the place of the version on the console.");
            return replaced + " " + (root.recipe.app ? qsTr("It will have its data.") : qsTr("It will have its saves."));
        }
    }
}
