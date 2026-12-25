pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The Import screen: from finding a drive to the end of the copy, one step
// at a time.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused element is drawn focused.
    required property bool showsFocus
    // Whether the screen has the focus, and its edges answer.
    property bool active: false

    readonly property int step: shell.importStep
    readonly property bool ended: [Shell.ImportDone, Shell.ImportDriveRemoved, Shell.ImportStorageFull].includes(step)
    readonly property bool needsDrive: [Shell.ImportNoDrive, Shell.ImportUnreadable, Shell.ImportNothingFound].includes(step)
    // What the end of an import lists: nothing after a removal, where only
    // the drive matters.
    readonly property bool listsEnd: step === Shell.ImportDone && (shell.importHeld > 0 || shell.importAlready > 0 || shell.importFailures > 0)
    //: %L1 is how many of the %Ln games are on the console.
    readonly property string partlyImported: qsTr("%L1 of %Ln games were imported.", "", shell.importGames).arg(shell.importImported)

    // The page of a recipe, or the list of what can be supplied for one of its
    // files, which show over the step.
    readonly property bool onRecipe: [Shell.ImportRecipe, Shell.ImportRecipeFile].includes(step)

    readonly property bool onDestination: step === Shell.ImportDestination

    //: Closes a screen that has nothing more to do.
    readonly property string finish: qsTr("OK")
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        const accept = label => [back,
            {
                button: HintBar.Accept,
                label: label
            }
        ];
        if (needsDrive)
            return accept(qsTr("Open"));
        if (ended)
            return [
                {
                    button: HintBar.Back,
                    label: finish
                }
            ];
        switch (step) {
        case Shell.ImportSeveralDrives:
            return accept(qsTr("Choose"));
        case Shell.ImportChoose:
            if (shell.importFocus >= shell.importFound)
                return accept(qsTr("Choose"));
            if (shell.importFocus < 0)
                return accept(shell.importSelected > 0 ? qsTr("Import %Ln games", "", shell.importSelected) : qsTr("Import games"));
            {
                //: Whether the focused game is among those to import.
                const include = accept(shell.importIncluded[shell.importFocus] ? qsTr("Exclude") : qsTr("Include"));
                const destination = {
                    button: HintBar.Menu,
                    //: What a button does: says which game of the console an update or an add-on is for.
                    label: qsTr("Choose its game")
                };
                return shell.foundMayGoIntoAGame ? [destination, ...include] : include;
            }
        case Shell.ImportCopy:
            return accept(qsTr("Stop importing"));
        case Shell.ImportDestination:
            return accept(qsTr("Choose"));
        case Shell.ImportRecipe:
        case Shell.ImportRecipeFile:
            return accept(recipePage.acceptHint);
        default:
            return [back];
        }
    }

    // The subject of an empty state or of a failure.
    function icon() {
        if (needsDrive)
            return "download-simple";
        switch (step) {
        case Shell.ImportDriveRemoved:
            return "usb";
        case Shell.ImportStorageFull:
            return "hard-drive";
        default:
            return "";
        }
    }

    function title() {
        switch (step) {
        case Shell.ImportReading:
            return qsTr("Reading the USB drive");
        case Shell.ImportUnreadable:
            return qsTr("This USB drive can't be read");
        case Shell.ImportNothingFound:
            return qsTr("No games found");
        case Shell.ImportSeveralDrives:
            return qsTr("Choose a USB drive");
        case Shell.ImportChoose:
            if (shell.importFound === 0)
                return qsTr("Games and apps to install");
            return shell.importNew === 0 ? qsTr("No new games") : qsTr("%Ln new games", "", shell.importNew);
        case Shell.ImportCopy:
            return qsTr("Importing games");
        case Shell.ImportDone:
            if (shell.importLostDrive)
                return qsTr("The drive for games was removed");
            if (shell.importUpdated > 0)
                return qsTr("%Ln games updated", "", shell.importUpdated);
            return shell.importImported === 0 ? qsTr("No games imported") : qsTr("%Ln games imported", "", shell.importImported);
        case Shell.ImportDriveRemoved:
            return qsTr("The USB drive was removed");
        case Shell.ImportStorageFull:
            return shell.importsToDrive ? qsTr("The drive for games is full") : qsTr("Storage is full");
        default:
            return qsTr("Import games");
        }
    }

    function body() {
        switch (step) {
        case Shell.ImportNoDrive:
            return qsTr("Copy your games onto a USB drive, then plug it into the console.");
        case Shell.ImportReading:
            return qsTr("Keep the USB drive connected.");
        case Shell.ImportUnreadable:
            return qsTr("Prepare it on a computer as described in the help, then copy your games again.");
        case Shell.ImportNothingFound:
            return qsTr("Hearth looks for games anywhere on the drive.");
        case Shell.ImportSeveralDrives:
            return qsTr("Several USB drives are connected.");
        case Shell.ImportChoose:
            {
                if (shell.importFound === 0)
                    //: %1 is the name of the USB drive.
                    return shell.importDrive !== "" ? qsTr("On the USB drive “%1”. Choose what to add to the console.").arg(shell.importDrive) : qsTr("Choose what to add to the console from the USB drive.");
                //: %1 is the name of the USB drive.
                const choose = shell.importDrive !== "" ? qsTr("On the USB drive “%1”. Choose the games to import.").arg(shell.importDrive) : qsTr("Choose the games to import from the USB drive.");
                const known = shell.importFreeBytes >= 0 && shell.importFits;
                //: %1 is a size, such as "1.3 GB".
                return known ? choose + "\n" + qsTr("Free space after import: %1").arg(Strings.size(shell.importFreeBytes - shell.importNeededBytes)) : choose;
            }
        case Shell.ImportCopy:
            if (shell.importsToDrive)
                return qsTr("Keep both drives connected until the end. You can go back home and play while games are copied.");
            return qsTr("Keep the USB drive connected until the end. You can go back home and play while games are copied.");
        case Shell.ImportDone:
            if (shell.importLostDrive)
                return partlyImported + " " + qsTr("Connect it again to import the rest.");
            if (shell.importHeld > 0)
                return qsTr("Keep the USB drive connected for the games that wait for you.");
            return shell.importImported > 0 && shell.importUpdated === 0 ? qsTr("They are at the front of home. You can unplug the USB drive.", "", shell.importImported) : qsTr("You can unplug the USB drive.");
        case Shell.ImportDriveRemoved:
            return partlyImported + " " + qsTr("Plug the drive back in to import the rest.");
        case Shell.ImportStorageFull:
            return partlyImported;
        default:
            return "";
        }
    }

    StageTemplate {
        id: stage

        anchors.fill: parent
        visible: root.step !== Shell.ImportHelp && !root.onRecipe && !root.onDestination
        shell: root.shell
        metrics: root.metrics
        active: root.active && visible
        icon: root.icon()
        title: root.title()
        body: root.body()
        //: %1 and %2 are sizes, such as "1.3 GB".
        warning: root.step === Shell.ImportChoose && !root.shell.importFits ? qsTr("Not enough space: %1 needed, %2 free. Exclude some games.").arg(Strings.size(root.shell.importNeededBytes)).arg(Strings.size(root.shell.importFreeBytes)) : ""
        action: root.needsDrive ? qsTr("How to prepare the drive") : root.ended && !root.listsEnd ? root.finish : ""
        actionFocused: root.showsFocus
        step: root.step === Shell.ImportChoose && root.shell.importFound > 0 ? 1 : root.step === Shell.ImportCopy ? 2 : root.step === Shell.ImportDone ? 3 : 0

        Loader {
            anchors.fill: parent
            sourceComponent: {
                if (root.listsEnd)
                    return end;
                switch (root.step) {
                case Shell.ImportReading:
                    return reading;
                case Shell.ImportSeveralDrives:
                    return drives;
                case Shell.ImportChoose:
                    return choice;
                case Shell.ImportCopy:
                    return copy;
                default:
                    return null;
                }
            }
        }
    }

    ImportHelp {
        anchors.fill: parent
        visible: root.step === Shell.ImportHelp
        shell: root.shell
        metrics: root.metrics
        active: root.active && visible
    }

    RecipePage {
        id: recipePage

        anchors.fill: parent
        visible: root.onRecipe
        shell: root.shell
        metrics: root.metrics
        showsFocus: root.showsFocus
        active: root.active && visible
    }

    DestinationPage {
        anchors.fill: parent
        visible: root.onDestination
        shell: root.shell
        metrics: root.metrics
        showsFocus: root.showsFocus
        active: root.active && visible
    }

    Component {
        id: reading

        Item {
            Column {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                spacing: root.metrics.space3

                ProgressBar {
                    width: parent.width
                    metrics: root.metrics
                    share: -1
                    reducedMotion: root.shell.reducedMotion
                }

                UiText {
                    metrics: root.metrics
                    textStyle: UiText.Label
                    color: Tokens.textSecondary
                    font.features: {
                        "tnum": 1
                    }
                    text: qsTr("%Ln files checked", "", root.shell.importChecked)
                }
            }
        }
    }

    Component {
        id: drives

        Item {
            Column {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width

                Repeater {
                    model: root.shell.importDrives

                    delegate: MenuRow {
                        required property int index
                        required property var modelData

                        width: stage.controlWidth
                        metrics: root.metrics
                        icon: "usb"
                        text: modelData.label !== "" ? modelData.label : qsTr("USB drive")
                        value: Strings.size(modelData.bytes)
                        cycles: false
                        focused: root.showsFocus && index === root.shell.importFocus
                    }
                }
            }
        }
    }

    Component {
        id: choice

        ImportChoice {
            metrics: root.metrics
            shell: root.shell
            showsFocus: root.showsFocus
        }
    }

    Component {
        id: copy

        Item {
            Column {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                spacing: root.metrics.space3

                Row {
                    id: subject

                    // Its scan does not change while a game is copied.
                    readonly property int game: root.shell.importCopying
                    readonly property int into: root.shell.importGoesInto[game] ?? -1

                    width: parent.width
                    spacing: root.metrics.space4

                    GameTile {
                        width: root.metrics.panelArt
                        height: root.metrics.panelArt
                        metrics: root.metrics
                        name: title.text
                        cover: subject.into >= 0 ? root.shell.titleCover(subject.into) : root.shell.foundCover(subject.game)
                        coverSize: width
                        showsTitle: false
                    }

                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: parent.width - root.metrics.panelArt - parent.spacing

                        UiText {
                            id: title

                            width: parent.width
                            metrics: root.metrics
                            textStyle: UiText.Heading
                            elide: Text.ElideRight
                            text: root.shell.foundTitle(subject.game)
                        }

                        UiText {
                            metrics: root.metrics
                            textStyle: UiText.Label
                            color: Tokens.textSecondary
                            //: Which game is being copied: %L1 is its place among the %L2 games.
                            text: qsTr("Game %L1 of %L2").arg(root.shell.importIndex + 1).arg(root.shell.importGames)
                        }
                    }
                }

                ProgressBar {
                    id: bar

                    width: parent.width
                    metrics: root.metrics
                    share: root.shell.importTotalBytes > 0 ? root.shell.importCopiedBytes / root.shell.importTotalBytes : 0
                }

                Item {
                    width: parent.width
                    // The time left goes under the progress when they do not
                    // fit side by side.
                    height: progress.height + (besideProgress ? 0 : left.height)

                    readonly property bool besideProgress: progress.width + root.metrics.space4 + left.width <= width

                    UiText {
                        id: progress

                        metrics: root.metrics
                        textStyle: UiText.Label
                        color: Tokens.textSecondary
                        font.features: {
                            "tnum": 1
                        }
                        //: Progress of the copy: %L1 is a percentage, %2 the size copied and %3 the whole size.
                        text: qsTr("%L1 % · %2 of %3").arg(Strings.wholePercent(root.shell.importCopiedBytes, root.shell.importTotalBytes)).arg(Strings.size(root.shell.importCopiedBytes)).arg(Strings.size(root.shell.importTotalBytes))
                    }

                    UiText {
                        id: left

                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        visible: root.shell.importRemainingSeconds >= 0
                        metrics: root.metrics
                        textStyle: UiText.Label
                        color: Tokens.textSecondary
                        text: Strings.timeLeft(root.shell.importRemainingSeconds)
                    }
                }

                Item {
                    width: parent.width
                    height: root.metrics.space5 + stop.height

                    PillButton {
                        id: stop

                        anchors.bottom: parent.bottom
                        minWidth: root.metrics.buttonStackWidth
                        width: Math.min(implicitWidth, parent.width)
                        metrics: root.metrics
                        focused: root.showsFocus
                        text: qsTr("Stop importing")
                    }
                }
            }
        }
    }

    Component {
        id: end

        Item {
            id: summary

            readonly property int failures: root.shell.importFailures
            readonly property real aboveList: home.height + root.metrics.space4 + (held.visible ? held.height : 0) + (already.visible ? already.height : 0) + (failures > 0 ? heading.height + root.metrics.space4 + root.metrics.space2 : 0)
            // Whole rows only.
            readonly property int lines: Math.max(1, Math.floor((height - aboveList) / ruler.implicitHeight))

            onLinesChanged: root.shell.setImportLines(lines)
            Component.onCompleted: root.shell.setImportLines(lines)

            // What a row shows of a file that was not imported.
            function entry(index) {
                const inside = root.shell.failureEntry(index);
                const file = root.shell.failureName(index);
                return {
                    //: A file inside another: %1 is its name, %2 the archive's.
                    text: inside !== "" ? qsTr("%1 in %2").arg(inside).arg(file) : file,
                    value: Strings.importFailure(root.shell.failureReason(index), root.shell.failureGame(index))
                };
            }

            MenuRuler {
                id: ruler

                width: parent.width
                metrics: root.metrics
                cycles: false
                count: summary.failures

                function entry(index: int): var {
                    return summary.entry(index);
                }
            }

            Item {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                height: summary.aboveList + list.height

                PillButton {
                    id: home

                    minWidth: root.metrics.buttonStackWidth
                    width: Math.min(implicitWidth, parent.width)
                    metrics: root.metrics
                    focused: root.showsFocus
                    text: root.finish
                }

                MenuRow {
                    id: held

                    y: home.height + root.metrics.space4
                    width: parent.width
                    visible: root.shell.importHeld > 0
                    metrics: root.metrics
                    //: Of games that couldn't be installed without the player: the list of transfers has them.
                    text: qsTr("Waiting for you in Transfers")
                    value: Strings.gameCount(root.shell.importHeld)
                    cycles: false
                }

                MenuRow {
                    id: already

                    y: home.height + root.metrics.space4 + (held.visible ? held.height : 0)
                    width: parent.width
                    visible: root.shell.importAlready > 0
                    metrics: root.metrics
                    text: qsTr("Already on the console")
                    value: Strings.gameCount(root.shell.importAlready)
                    cycles: false
                }

                UiText {
                    id: heading

                    x: root.metrics.rowPadding
                    y: summary.aboveList - root.metrics.space2 - height
                    visible: summary.failures > 0
                    metrics: root.metrics
                    textStyle: UiText.Caption
                    color: Tokens.textTertiary
                    text: qsTr("Not imported")
                }

                ListView {
                    id: list

                    y: summary.aboveList
                    width: parent.width
                    height: Math.min(summary.failures, summary.lines) * ruler.implicitHeight
                    clip: true
                    interactive: false
                    model: summary.failures
                    contentY: root.shell.importFirstLine * ruler.implicitHeight

                    delegate: MenuRow {
                        required property int index
                        readonly property var entry: summary.entry(index)

                        width: list.width
                        height: ruler.implicitHeight
                        metrics: root.metrics
                        text: entry.text
                        textElide: Text.ElideMiddle
                        value: entry.value
                        cycles: false
                    }
                }

                ScrollIndicator {
                    anchors.left: list.right
                    anchors.leftMargin: root.metrics.space4
                    y: list.y
                    height: list.height
                    metrics: root.metrics
                    total: summary.failures
                    shown: summary.lines
                    from: root.shell.importFirstLine
                }
            }
        }
    }
}
