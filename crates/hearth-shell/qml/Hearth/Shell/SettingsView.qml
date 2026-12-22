pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The Settings screen: the sections on the left, and on the right the rows
// of the selected one, or the page one of them opened.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused section or row is drawn focused.
    required property bool showsFocus
    // Whether the screen has the focus, and its edges answer.
    property bool active: false

    readonly property bool inSections: shell.settingsPlace === Shell.AtSections
    readonly property bool inRows: shell.settingsPlace === Shell.AtRows
    readonly property int focusedRow: inRows && shell.settingsFocus >= 0 ? shell.settingsRows[shell.settingsFocus] : -1
    readonly property real contentBottom: height - metrics.descriptionBottom
    readonly property real contentX: divider.x + metrics.space5
    //: What a button does to a setting that is on.
    readonly property string turnOff: qsTr("Turn off")
    //: What a button does to a setting that is off.
    readonly property string turnOn: qsTr("Turn on")
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        if ((inSections && shell.settingsFocus >= 0) || opensPage(focusedRow) || shell.storageFocus >= 0)
            return [back,
                {
                    button: HintBar.Accept,
                    label: qsTr("Choose")
                }
            ];
        if (toggles(focusedRow))
            return [back,
                {
                    button: HintBar.Accept,
                    label: isOn(focusedRow) ? turnOff : turnOn
                }
            ];
        if (cycles(focusedRow))
            return [back,
                {
                    button: HintBar.LeftRight,
                    //: What left and right do on a setting: they go through its choices.
                    label: qsTr("Adjust")
                }
            ];
        return [back];
    }

    function sectionIcon(section) {
        switch (section) {
        case Shell.DisplaySection:
            return "monitor";
        case Shell.ControllersSection:
            return "game-controller";
        case Shell.StorageSection:
            return "hard-drive";
        default:
            return "gear-six";
        }
    }

    function sectionLabel(section) {
        switch (section) {
        case Shell.DisplaySection:
            //: The section of the settings of the picture and the screens.
            return qsTr("Display");
        case Shell.ControllersSection:
            return qsTr("Controllers");
        case Shell.StorageSection:
            return qsTr("Storage");
        default:
            return qsTr("System");
        }
    }

    function label(row) {
        switch (row) {
        case Shell.InterfaceSizeRow:
            return qsTr("Interface size");
        case Shell.ScreenOffRow:
            return qsTr("Screen off after");
        case Shell.SleepAfterRow:
            return qsTr("Sleep after");
        case Shell.PictureRow:
            //: The look of the picture of games.
            return qsTr("Picture");
        case Shell.SurroundRow:
            return qsTr("Around the picture");
        case Shell.FillScreenRow:
            return qsTr("Fill the screen");
        case Shell.DisplayModeRow:
            //: Which screens are on.
            return qsTr("Screen");
        case Shell.ButtonsInGamesRow:
            return qsTr("Buttons in games");
        case Shell.VibrationRow:
            return qsTr("Vibration");
        case Shell.GamesRow:
            return qsTr("Games on the console");
        case Shell.SavesRow:
            return qsTr("Saves");
        case Shell.OrphanSavesRow:
            return qsTr("Saves without a game");
        case Shell.OtherDataRow:
            return qsTr("System and other data");
        case Shell.FreeSpaceRow:
            return qsTr("Free space");
        case Shell.ReducedMotionRow:
            return qsTr("Reduced motion");
        case Shell.AboutRow:
            return qsTr("About");
        default:
            return "";
        }
    }

    // Its part of the bar under the rows of Storage. The saves without a
    // game are among the saves, and have none.
    function usageColour(row) {
        switch (row) {
        case Shell.GamesRow:
            return Tokens.usageGames;
        case Shell.SavesRow:
            return Tokens.usageSaves;
        case Shell.OtherDataRow:
            return Tokens.usageOther;
        case Shell.FreeSpaceRow:
            return Tokens.usageFree;
        default:
            return "transparent";
        }
    }

    function description(row) {
        switch (row) {
        case Shell.InterfaceSizeRow:
            return qsTr("Makes text and controls larger on all screens.");
        case Shell.ScreenOffRow:
            return qsTr("The screen dims, then turns off when the console isn't used. Any button wakes it.");
        case Shell.SleepAfterRow:
            return qsTr("The console goes to sleep when it isn't used. A paused game stays paused.");
        case Shell.PictureRow:
            //: The choices of the picture are named as in their own strings:
            //: Sharp, Soft and Original screen.
            return qsTr("Sharp keeps every pixel crisp. Soft smooths the picture. Original screen shows each game as it looked on its console's own screen.");
        case Shell.SurroundRow:
            return qsTr("What fills the screen around the picture when its shape differs from the screen's.");
        case Shell.FillScreenRow:
            return qsTr("Stretches the picture to the whole screen.");
        case Shell.DisplayModeRow:
            return qsTr("Chooses which screens are on while an external display is connected.");
        case Shell.ButtonsInGamesRow:
            return qsTr("Original layout keeps each button where the game's own controller had it. Matching labels puts A on the button marked A, when your controller has one.");
        case Shell.VibrationRow:
            return qsTr("Lets games make controllers vibrate.");
        case Shell.ReducedMotionRow:
            return qsTr("Replaces slides with short fades.");
        default:
            return "";
        }
    }

    // The header over the first row of a group.
    function header(row) {
        switch (row) {
        case Shell.PictureRow:
            return qsTr("Game picture");
        case Shell.DisplayModeRow:
            //: The header of the settings of the console's and external displays.
            return qsTr("Screens");
        case Shell.ReducedMotionRow:
            return qsTr("Accessibility");
        case Shell.AboutRow:
            //: The header of what concerns the system itself.
            return qsTr("Software");
        default:
            return "";
        }
    }

    function value(row) {
        switch (row) {
        case Shell.InterfaceSizeRow:
            return Strings.interfaceSize(shell.interfaceSize);
        case Shell.ScreenOffRow:
            return Strings.delay(shell.screenOffMinutes);
        case Shell.SleepAfterRow:
            return Strings.delay(shell.sleepMinutes);
        case Shell.PictureRow:
            return Strings.picture(shell.picture);
        case Shell.SurroundRow:
            return Strings.surround(shell.surround);
        case Shell.DisplayModeRow:
            return Strings.displayMode(shell.screenChoice);
        case Shell.ButtonsInGamesRow:
            return Strings.buttonLayout(shell.buttonsInGames);
        case Shell.GamesRow:
            {
                const count = Strings.gameCount(shell.storageGames.length);
                //: %1 is a size, %2 how many games or saves take it.
                return shell.storageGames.length > 0 ? qsTr("%1 · %2").arg(Strings.size(shell.storageGamesBytes)).arg(count) : count;
            }
        case Shell.SavesRow:
            return measured(shell.storageSavesBytes);
        case Shell.OrphanSavesRow:
            //: %1 is a size, %2 how many games or saves take it.
            return qsTr("%1 · %2").arg(Strings.size(shell.storageOrphansBytes)).arg(Strings.saveCount(shell.storageOrphans.length));
        case Shell.OtherDataRow:
            return measured(shell.storageOtherBytes);
        case Shell.FreeSpaceRow:
            return measured(shell.storageFreeBytes);
        default:
            return "";
        }
    }

    // A size of the storage, once known.
    function measured(bytes) {
        return shell.storageMeasured ? Strings.size(bytes) : qsTr("Calculating…");
    }

    // Whether a row is only read, and never has the focus.
    function readOnly(row) {
        return shell.settingsSection === Shell.StorageSection && !opensPage(row);
    }

    // Whether left and right change the value of a row.
    function cycles(row) {
        return value(row) !== "" && !opensPage(row) && !readOnly(row);
    }

    function toggles(row) {
        return row === Shell.FillScreenRow || row === Shell.VibrationRow || row === Shell.ReducedMotionRow;
    }

    function isOn(row) {
        switch (row) {
        case Shell.FillScreenRow:
            return shell.fillScreen;
        case Shell.VibrationRow:
            return shell.vibration;
        case Shell.ReducedMotionRow:
            return shell.reducedMotion;
        default:
            return false;
        }
    }

    function opensPage(row) {
        return row === Shell.AboutRow || row === Shell.OrphanSavesRow || (row === Shell.GamesRow && shell.storageGames.length > 0);
    }

    Column {
        id: sections

        x: root.metrics.marginX - root.metrics.rowPadding
        y: root.metrics.contentTop
        width: root.metrics.settingsNavWidth
        transform: Nudge {
            id: sectionsNudge

            metrics: root.metrics
        }

        Repeater {
            model: root.shell.settingsSections

            delegate: MenuRow {
                required property int modelData

                width: sections.width
                metrics: root.metrics
                text: root.sectionLabel(modelData)
                icon: root.sectionIcon(modelData)
                selected: modelData === root.shell.settingsSection
                focused: selected && root.inSections && root.showsFocus
                tint: selected ? Tokens.textPrimary : Tokens.textSecondary
            }
        }
    }

    Rectangle {
        id: divider

        x: sections.x + sections.width + root.metrics.rowPadding
        y: root.metrics.contentTop
        width: 1
        height: root.contentBottom - y
        color: Tokens.stroke
    }

    Item {
        id: content

        anchors.left: parent.left
        anchors.leftMargin: root.contentX
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        height: parent.height
        transform: Nudge {
            id: contentNudge

            metrics: root.metrics
        }

        Item {
            anchors.fill: parent
            opacity: root.inSections || root.inRows ? 1 : 0
            visible: opacity > 0

            CrossFade on opacity {}

            RowList {
                id: rows

                // A header's own height, and the space under it.
                readonly property real headerHeight: root.metrics.captionLine + root.metrics.space2
                readonly property real endLimit: {
                    if (description.text !== "")
                        return description.y - root.metrics.space4;
                    return fullness.visible ? fullness.y - root.metrics.space4 : root.contentBottom;
                }

                anchors.left: parent.left
                anchors.right: parent.right
                // The first row is level with the first section, its header
                // above.
                y: root.metrics.contentTop - headerHeight
                height: endLimit - y
                metrics: root.metrics
                shell: root.shell
                focusIndex: root.shell.settingsFocus
                lastFocusIndex: root.shell.settingsRows.map(row => !root.readOnly(row)).lastIndexOf(true)
                endRoom: usage.visible ? root.metrics.space5 + usage.height : 0
                places: {
                    let y = headerHeight;
                    return root.shell.settingsRows.map((row, i) => {
                        const headed = root.header(row) !== "";
                        if (i > 0)
                            y += metrics.rowHeight + (headed ? metrics.space4 + headerHeight : 0);
                        return {
                            top: y,
                            stop: i === 0 || headed ? y - headerHeight : y
                        };
                    });
                }

                Repeater {
                    model: root.shell.settingsRows

                    delegate: MenuRow {
                        id: row

                        required property int index
                        required property int modelData

                        y: rows.places[index]?.top ?? 0
                        width: rows.width
                        metrics: root.metrics
                        leadingWidth: root.shell.settingsSection === Shell.StorageSection ? root.metrics.usageDot : 0
                        text: root.label(modelData)
                        value: root.value(modelData)
                        cycles: root.cycles(modelData)
                        toggles: root.toggles(modelData)
                        on: root.isOn(modelData)
                        opensPage: root.opensPage(modelData)
                        focused: modelData === root.focusedRow && root.showsFocus

                        Rectangle {
                            x: root.metrics.rowPadding
                            anchors.verticalCenter: parent.verticalCenter
                            width: root.metrics.usageDot
                            height: width
                            radius: width / 2
                            color: root.usageColour(row.modelData)
                        }

                        UiText {
                            x: root.metrics.rowPadding
                            y: -rows.headerHeight
                            metrics: root.metrics
                            textStyle: UiText.Caption
                            color: Tokens.textTertiary
                            text: root.header(row.modelData)
                        }
                    }
                }

                StorageUsage {
                    id: usage

                    x: root.metrics.rowPadding
                    y: rows.listEnd() - height
                    width: rows.width - 2 * x
                    visible: root.shell.settingsSection === Shell.StorageSection && root.shell.storageMeasured
                    shell: root.shell
                    metrics: root.metrics
                }
            }

            UiText {
                id: description

                x: root.metrics.rowPadding
                y: root.contentBottom - height
                width: Math.min(root.metrics.readingWidth, parent.width - 2 * x)
                metrics: root.metrics
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                visible: root.showsFocus
                text: root.description(root.focusedRow)
            }

            // The rows of Storage have no description, whose place it takes.
            StorageWarning {
                id: fullness

                x: root.metrics.rowPadding
                y: root.contentBottom - height
                width: description.width
                visible: usage.visible && root.shell.storageFullness !== Shell.StorageRoomy
                shell: root.shell
                metrics: root.metrics
            }
        }

        AboutPage {
            y: root.metrics.contentTop
            width: parent.width
            shell: root.shell
            metrics: root.metrics
            opacity: root.shell.settingsPlace === Shell.AtAbout ? 1 : 0
            visible: opacity > 0

            CrossFade on opacity {}
        }

        StoragePage {
            open: root.shell.settingsPlace === Shell.AtGames
            title: qsTr("Games on the console")
            description: qsTr("Games, largest first. Choose one to remove it.")
            count: root.shell.storageGames.length
            labelAt: row => root.shell.titleName(root.shell.storageGames[row])
            hueAt: row => root.shell.titleHue(root.shell.storageGames[row])
            coverAt: row => root.shell.titleCover(root.shell.storageGames[row])
            valueAt: row => greyedAt(row) ? Strings.gameInUse(labelAt(row), root.shell.storageGameClosing) : Strings.size(root.shell.titleBytes(root.shell.storageGames[row]))
            greyedAt: row => root.shell.storageGames[row] === root.shell.storageGameInUse
        }

        StoragePage {
            open: root.shell.settingsPlace === Shell.AtOrphanSaves
            title: qsTr("Saves without a game")
            count: root.shell.storageOrphans.length
            labelAt: row => root.shell.storageOrphans[row]?.title || qsTr("Unknown game")
            hueAt: row => root.shell.storageOrphans[row]?.hue ?? -1
            valueAt: row => {
                const save = root.shell.storageOrphans[row];
                // Read before the count when a save goes.
                if (!save)
                    return "";
                const size = Strings.size(save.bytes);
                const owner = Strings.player(save.owner, save.ownerNumber);
                //: %1 is the name of a player, %2 the size of their save.
                return owner !== "" ? qsTr("%1 · %2", "player and size").arg(owner).arg(size) : size;
            }
            greyedAt: () => false
        }
    }

    component StoragePage: StorageList {
        y: root.metrics.contentTop
        width: parent.width - root.metrics.space4 - root.metrics.scrollIndicatorWidth
        height: root.contentBottom - y
        shell: root.shell
        metrics: root.metrics
        showsFocus: root.showsFocus
        opacity: open ? 1 : 0
        visible: opacity > 0

        CrossFade on opacity {}
    }

    component CrossFade: Behavior {
        NumberAnimation {
            duration: Tokens.durationSlow
            easing.type: Tokens.easingMove
        }
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            (root.inSections ? sectionsNudge : contentNudge).play(direction);
        }
    }
}
