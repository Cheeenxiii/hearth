pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The page of a recipe: what its program is, the button that installs it and
// the files that the player supplies, or the list of those that can be
// supplied for one of them.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused element is drawn focused.
    required property bool showsFocus
    // Whether the screen has the focus, and its edges answer.
    property bool active: false

    readonly property var recipe: shell.recipe
    readonly property bool choosing: shell.importStep === Shell.ImportRecipeFile
    readonly property string refusal: (recipe.refusal ?? -1) < 0 ? "" : Strings.notice(recipe.refusal, recipe.refusalName, recipe.app, 0, 0)
    //: A button: installs a newer version of a program, in place of the one on the console.
    readonly property string install: recipe.updates ? qsTr("Update") : qsTr("Install")
    readonly property string acceptHint: choosing || shell.recipeFocus > 0 ? qsTr("Choose") : install

    // What the program is and what it can do.
    function facts(): string {
        const can = [];
        if (recipe.older)
            can.push(qsTr("The console has a newer version."));
        if (recipe.network)
            can.push(qsTr("Uses the network."));
        if (recipe.drives)
            can.push(qsTr("Can read everything on the USB drives you connect."));
        if (recipe.playerName)
            can.push(qsTr("Receives the name of your profile."));
        //: %1 is the version of an app, as its makers write it.
        const app = qsTr("App · version %1");
        //: %1 is the version of a game, as its makers write it.
        const game = qsTr("Game · version %1");
        const version = (recipe.app ? app : game).arg(recipe.version);
        return can.length > 0 ? `${version}\n${can.join(" ")}` : version;
    }

    // Who made the program, and under which licence.
    function credits(): list<string> {
        const facts = [];
        //: %1 is the name of a licence, such as "GPL-3.0-or-later".
        facts.push(recipe.licence !== "" ? qsTr("Licence: %1").arg(recipe.licence) : qsTr("Several licences"));
        if (recipe.build === Shell.RebuiltBuild)
            //: %1 is the name of who built a program that others wrote.
            facts.push(qsTr("Built by %1, not by the project that makes it.").arg(recipe.builder));
        else if (recipe.build === Shell.ModifiedBuild)
            //: %1 is the name of who changed and built a program that others wrote.
            facts.push(qsTr("Changed and built by %1, not by the project that makes it.").arg(recipe.builder));
        if (recipe.publishers !== "")
            //: %1 names one or several publishers.
            facts.push(qsTr("Some of its parts are published by %1.").arg(recipe.publishers));
        return facts;
    }

    function chosen(file: var): string {
        if (file.from !== Shell.FromNowhere)
            return supplied(file);
        if (!file.offered)
            return qsTr("Not found");
        //: Nothing is chosen for a file, which can be left out, or which must be chosen.
        return file.optional ? qsTr("None") : qsTr("To choose");
    }

    // What a file or an entry of its list takes.
    function supplied(supply: var): string {
        //: The copy of a file that the version of a program on the console uses.
        return supply.from === Shell.FromProgram ? qsTr("The one already used") : supply.name;
    }

    function origin(supply: var): string {
        switch (supply.from) {
        case Shell.FromDrive:
            return Strings.drive(shell.importDrive);
        case Shell.FromGame:
        case Shell.FromProgram:
            return qsTr("On the console");
        default:
            return "";
        }
    }

    StageTemplate {
        id: stage

        anchors.fill: parent
        shell: root.shell
        metrics: root.metrics
        active: root.active
        titleLines: root.metrics.narrow ? 2 : 3
        title: root.choosing ? root.recipe.choosing : root.recipe.title ?? ""
        body: {
            if (root.recipe.title === undefined)
                return "";
            //: %1 is the title of a game or an app.
            return root.choosing ? qsTr("Choose what %1 will use.").arg(root.recipe.title) : root.facts();
        }
        warning: root.choosing ? "" : root.recipe.said ?? ""

        Loader {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            height: Math.min(implicitHeight, parent.height)
            sourceComponent: root.choosing ? supplies : page
        }
    }

    Component {
        id: page

        Item {
            implicitHeight: list.contentHeight

            RowList {
                id: list

                anchors.fill: parent
                metrics: root.metrics
                focusIndex: root.shell.recipeFocus
                endRoom: credits.anchors.topMargin + credits.height
                places: [
                    {
                        top: 0,
                        bottom: header.height,
                        stop: 0
                    },
                    ...root.shell.recipeFiles.map((file, i) => ({
                                top: header.height + i * ruler.implicitHeight,
                                bottom: header.height + (i + 1) * ruler.implicitHeight,
                                stop: i === 0 ? section.y : header.height + i * ruler.implicitHeight
                            }))
                ]

                Item {
                    id: header

                    width: list.width
                    height: button.height + (reason.visible ? reason.height : 0) + (section.visible ? root.metrics.space4 + section.height + root.metrics.space2 : 0)

                    PillButton {
                        id: button

                        x: root.metrics.narrow ? root.metrics.rowPadding : 0
                        minWidth: root.metrics.buttonStackWidth
                        width: Math.min(implicitWidth, parent.width - 2 * x)
                        metrics: root.metrics
                        held: root.refusal !== ""
                        focused: root.showsFocus && root.shell.recipeFocus === 0
                        //: %1 is a button, "Install" or "Update", and %2 the size of the program.
                        text: root.recipe.bytes > 0 ? qsTr("%1 · %2").arg(root.install).arg(Strings.size(root.recipe.bytes)) : root.install
                    }

                    UiText {
                        id: reason

                        anchors.top: button.bottom
                        x: root.metrics.rowPadding
                        width: parent.width - 2 * x
                        visible: root.refusal !== ""
                        metrics: root.metrics
                        textStyle: UiText.Label
                        color: Tokens.textSecondary
                        wrapMode: Text.Wrap
                        text: root.refusal
                    }

                    UiText {
                        id: section

                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: root.metrics.space2
                        x: root.metrics.rowPadding
                        visible: root.shell.recipeFiles.length > 0
                        metrics: root.metrics
                        textStyle: UiText.Caption
                        color: Tokens.textTertiary
                        //: Over the files that a program needs and that the player owns.
                        text: qsTr("Your files")
                    }
                }

                MenuRuler {
                    id: ruler

                    width: list.width
                    metrics: root.metrics
                    opensPage: true
                    count: root.shell.recipeFiles.length

                    function entry(index: int): var {
                        const file = root.shell.recipeFiles[index];
                        return {
                            text: file.label,
                            value: root.chosen(file)
                        };
                    }
                }

                Repeater {
                    model: root.shell.recipeFiles

                    delegate: MenuRow {
                        required property int index
                        required property var modelData

                        y: header.height + index * height
                        width: list.width
                        height: ruler.implicitHeight
                        metrics: root.metrics
                        text: modelData.label
                        value: root.chosen(modelData)
                        opensPage: true
                        focused: root.showsFocus && index + 1 === root.shell.recipeFocus
                    }
                }

                UiText {
                    id: credits

                    anchors.top: header.bottom
                    anchors.topMargin: root.shell.recipeFiles.length * ruler.implicitHeight + root.metrics.space4
                    x: root.metrics.rowPadding
                    width: list.width - 2 * x
                    metrics: root.metrics
                    textStyle: UiText.Caption
                    color: Tokens.textSecondary
                    wrapMode: Text.Wrap
                    // Whole or not at all, as the rows.
                    visible: list.scroll + list.height >= list.contentHeight
                    text: root.credits().join("\n")
                }
            }

            ScrollIndicator {
                anchors.left: list.right
                anchors.leftMargin: root.metrics.scrollIndicatorGap
                height: list.height
                metrics: root.metrics
                total: list.contentHeight
                shown: list.height
                from: list.contentY
            }
        }
    }

    Component {
        id: supplies

        Item {
            implicitHeight: list.contentHeight

            ChoiceList {
                id: list

                width: parent.width
                metrics: root.metrics
                showsFocus: root.showsFocus
                focusIndex: root.shell.recipeFocus
                maxHeight: parent.height
                rows: root.shell.recipeSupplies.map(supply => ({
                            //: Leaves out a file that a program can do without.
                            text: supply.from === Shell.FromNowhere ? qsTr("None") : root.supplied(supply),
                            detail: root.origin(supply),
                            checked: supply.checked
                        }))
            }

            ScrollIndicator {
                anchors.left: list.right
                anchors.leftMargin: root.metrics.scrollIndicatorGap
                height: list.height
                metrics: root.metrics
                total: list.contentHeight
                shown: list.height
                from: list.contentY
            }
        }
    }
}
