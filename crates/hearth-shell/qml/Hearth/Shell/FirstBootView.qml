pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The first boot: one step per screen, over the date and time the lists of
// the time zones, and over the profile the pictures.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused element is drawn focused.
    required property bool showsFocus
    // The name of the confirm button's glyph.
    required property string confirmGlyph
    // Whether the screen has the focus, and its edges answer.
    property bool active: false

    readonly property bool zonesOpen: shell.zoneRegion >= 0
    readonly property bool picturesOpen: shell.firstBootOpen && shell.profilesPlace === Shell.AtProfilePicture
    // Tells the page that shows from the others.
    readonly property string page: {
        if (shell.profilesPlace === Shell.AtProfilePicture)
            return "pictures";
        if (shell.firstBootHelp)
            return "help";
        if (shell.zoneRegion >= 0)
            return shell.zoneCity < 0 ? "regions" : "cities";
        return `step ${shell.firstBootStep}`;
    }
    readonly property int clockRow: shell.firstBootStep === Shell.DateAndTimeStep && !zonesOpen ? shell.firstBootFocus : -1
    // The buttons of the last step, each with its hint.
    readonly property var gamesButtons: {
        const prepare = {
            text: qsTr("How to prepare the drive"),
            hint: qsTr("Open")
        };
        const go = label => ({
                    text: label,
                    hint: label
                });
        const home = go(qsTr("Go to home"));
        return shell.firstBootGames > 0 ? [prepare, go(qsTr("Import %Ln games", "", shell.firstBootGames)), home] : [prepare, home];
    }
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        const choose = {
            button: HintBar.Accept,
            label: qsTr("Choose")
        };
        const next = {
            button: HintBar.Accept,
            //: Goes on to the next step.
            label: qsTr("Next")
        };
        if (shell.editedField !== Shell.NoField)
            return Strings.clockHints(true);
        if (shell.firstBootHelp)
            return [back];
        if (picturesOpen)
            return [back, choose];
        switch (clockRow) {
        case Shell.DateRow:
        case Shell.TimeRow:
            return Strings.clockHints(false);
        case Shell.TimeFormatRow:
            return [back,
                {
                    button: HintBar.LeftRight,
                    label: qsTr("Adjust")
                }
            ];
        case Shell.NextRow:
            return [back, next];
        }
        switch (shell.firstBootStep) {
        case Shell.LanguageStep:
            return [choose];
        case Shell.ControllerStep:
            {
                const focused = shell.controllers[shell.firstBootFocus];
                if (focused === undefined || focused.responds)
                    return [back, next];
                return [back,
                    {
                        button: HintBar.Accept,
                        //: Checks that a controller responds.
                        label: qsTr("Check")
                    }
                ];
            }
        case Shell.ProfileStep:
            return [back, shell.firstBootFocus === 2 ? next : choose];
        case Shell.GamesStep:
            return [back,
                {
                    button: HintBar.Accept,
                    label: gamesButtons[shell.firstBootFocus]?.hint ?? ""
                }
            ];
        default:
            return [back, choose];
        }
    }

    function connectionName(connection) {
        switch (connection) {
        case Shell.BuiltIn:
            //: How a controller is connected: it is part of the console.
            return qsTr("Built in");
        case Shell.Usb:
            return qsTr("USB");
        case Shell.Bluetooth:
            return qsTr("Bluetooth");
        default:
            return "";
        }
    }

    component Stage: StageTemplate {
        required property int stage

        anchors.fill: parent
        shell: root.shell
        metrics: root.metrics
        visible: root.shell.firstBootStep === stage && !root.zonesOpen && !root.picturesOpen && !root.shell.firstBootHelp
    }

    Item {
        anchors.fill: parent
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }

        Stage {
            stage: Shell.LanguageStep
            title: qsTr("Language")
            body: qsTr("Choose the language of the console. You can change it later in Settings.")

            ChoiceList {
                y: root.metrics.narrow ? 0 : (parent.height - height) / 2
                width: parent.width
                maxHeight: parent.height
                metrics: root.metrics
                showsFocus: root.showsFocus
                focusIndex: root.shell.firstBootStep === Shell.LanguageStep ? root.shell.firstBootFocus : -1
                rows: root.shell.languages.map(name => ({
                            text: name
                        }))
            }
        }

        Stage {
            stage: Shell.ControllerStep
            title: qsTr("Your controller")
            //: A picture of the button shows under the text.
            body: qsTr("Press this button to check that it responds.")
            glyph: root.confirmGlyph

            ChoiceList {
                y: root.metrics.narrow ? 0 : (parent.height - height) / 2
                width: parent.width
                maxHeight: parent.height
                metrics: root.metrics
                showsFocus: root.showsFocus
                focusIndex: root.shell.firstBootStep === Shell.ControllerStep ? root.shell.firstBootFocus : -1
                checkColor: Tokens.success
                rows: root.shell.controllers.map(controller => ({
                            player: controller.player,
                            text: Strings.controllerNumber(controller.player),
                            detail: [root.connectionName(controller.connection), controller.name].filter(part => part !== "").join(" · "),
                            //: The controller works: its button was pressed.
                            value: controller.responds ? qsTr("Responds") : "",
                            checked: controller.responds
                        }))
            }
        }

        Stage {
            stage: Shell.DateAndTimeStep
            title: qsTr("Date and time")
            body: root.shell.networkSetsClock ? Strings.networkSetsClock : qsTr("Set the clock of the console. You can change it later in Settings.")

            RowList {
                id: clockRows

                y: root.metrics.narrow ? 0 : (parent.height - height) / 2
                width: parent.width
                height: Math.min(contentHeight, parent.height)
                metrics: root.metrics
                focusIndex: [Shell.TimeZoneRow, Shell.DateRow, Shell.TimeRow, Shell.TimeFormatRow, Shell.NextRow].indexOf(root.clockRow)

                MenuRow {
                    id: zoneRow

                    y: clockRows.topOf(zoneRow)
                    width: parent.width
                    metrics: root.metrics
                    text: qsTr("Time zone")
                    value: Strings.timeZone(root.shell, WallClock.today)
                    opensPage: true
                    focused: root.clockRow === Shell.TimeZoneRow && root.showsFocus
                }

                DateRow {
                    id: dateRow

                    y: clockRows.topOf(dateRow)
                    width: parent.width
                    shell: root.shell
                    metrics: root.metrics
                    focused: root.clockRow === Shell.DateRow && root.showsFocus
                }

                TimeRow {
                    id: timeRow

                    y: clockRows.topOf(timeRow)
                    width: parent.width
                    shell: root.shell
                    metrics: root.metrics
                    focused: root.clockRow === Shell.TimeRow && root.showsFocus
                }

                MenuRow {
                    id: formatRow

                    y: clockRows.topOf(formatRow)
                    width: parent.width
                    metrics: root.metrics
                    text: qsTr("Time format")
                    value: Strings.hourCycle(root.shell.twelveHour)
                    focused: root.clockRow === Shell.TimeFormatRow && root.showsFocus
                }

                PillButton {
                    id: clockNext

                    readonly property real gapAbove: root.metrics.narrow ? root.metrics.space1 : root.metrics.space5

                    x: root.metrics.narrow ? root.metrics.rowPadding : 0
                    y: clockRows.topOf(clockNext)
                    minWidth: root.metrics.buttonStackWidth
                    width: Math.min(implicitWidth, parent.width)
                    metrics: root.metrics
                    //: Goes on to the next step.
                    text: qsTr("Next")
                    focused: root.clockRow === Shell.NextRow && root.showsFocus
                }
            }
        }

        Stage {
            stage: Shell.InterfaceSizeStep
            title: qsTr("Interface size")
            body: qsTr("You can change it later in Settings.")

            ChoiceList {
                y: root.metrics.narrow ? 0 : (parent.height - height) / 2
                width: parent.width
                maxHeight: parent.height
                metrics: root.metrics
                showsFocus: root.showsFocus
                focusIndex: root.shell.firstBootStep === Shell.InterfaceSizeStep ? root.shell.firstBootFocus : -1
                rows: root.shell.interfaceSizes.map(size => ({
                            text: Strings.interfaceSize(size),
                            checked: size === root.shell.interfaceSize
                        }))
            }
        }

        Stage {
            id: profile

            readonly property int focusIndex: root.shell.firstBootStep === stage && root.showsFocus ? root.shell.firstBootFocus : -1

            stage: Shell.ProfileStep
            title: qsTr("Your profile")
            body: qsTr("Choose a picture and a name. You can change them later from home.")

            RowList {
                id: profileRows

                y: root.metrics.narrow ? 0 : (parent.height - height) / 2
                width: parent.width
                height: Math.min(contentHeight, parent.height)
                metrics: root.metrics
                // Under the picture.
                focusIndex: profile.focusIndex + 1

                Avatar {
                    id: portrait

                    readonly property real gapAbove: root.metrics.narrow ? root.metrics.space1 : 0

                    x: root.metrics.rowPadding
                    y: profileRows.topOf(portrait)
                    width: root.metrics.narrow ? root.metrics.panelArt : root.metrics.avatarTile
                    metrics: root.metrics
                    picture: root.shell.avatarSource(root.shell.chosenProfile.avatar)
                }

                MenuRow {
                    id: nameRow

                    readonly property real gapAbove: root.metrics.space4

                    y: profileRows.topOf(nameRow)
                    width: parent.width
                    metrics: root.metrics
                    //: What a player is called.
                    text: qsTr("Name")
                    value: Strings.profileName(root.shell.chosenProfile)
                    opensPage: true
                    focused: profile.focusIndex === 0
                }

                MenuRow {
                    id: pictureRow

                    y: profileRows.topOf(pictureRow)
                    width: parent.width
                    metrics: root.metrics
                    //: The picture that stands for a player.
                    text: qsTr("Picture")
                    opensPage: true
                    focused: profile.focusIndex === 1
                }

                PillButton {
                    id: profileNext

                    readonly property real gapAbove: root.metrics.narrow ? root.metrics.space1 : root.metrics.space5

                    x: root.metrics.narrow ? root.metrics.rowPadding : 0
                    y: profileRows.topOf(profileNext)
                    minWidth: root.metrics.buttonStackWidth
                    width: Math.min(implicitWidth, parent.width)
                    metrics: root.metrics
                    //: Goes on to the next step.
                    text: qsTr("Next")
                    focused: profile.focusIndex === 2
                }
            }
        }

        Stage {
            stage: Shell.GamesStep
            title: qsTr("Your games")
            body: qsTr("Copy your games onto a USB drive, then plug it into the console. Hearth offers to import them.")

            Column {
                id: buttons

                // As wide as the longest label asks.
                readonly property real buttonWidth: Math.min(parent.width, Math.max(...Array.from(children).map(button => button.implicitWidth)))

                x: root.metrics.narrow ? root.metrics.rowPadding : 0
                y: root.metrics.narrow ? 0 : (parent.height - height) / 2
                spacing: root.metrics.space3

                Repeater {
                    model: root.gamesButtons

                    delegate: PillButton {
                        required property int index
                        required property var modelData

                        minWidth: root.metrics.buttonStackWidth
                        width: buttons.buttonWidth
                        metrics: root.metrics
                        text: modelData.text
                        focused: root.shell.firstBootStep === Shell.GamesStep && root.shell.firstBootFocus === index && root.showsFocus
                    }
                }
            }
        }

        AvatarGrid {
            anchors.fill: parent
            shell: root.shell
            metrics: root.metrics
            showsFocus: root.showsFocus
            visible: root.picturesOpen
        }

        ImportHelp {
            anchors.fill: parent
            shell: root.shell
            metrics: root.metrics
            visible: root.shell.firstBootHelp
        }

        Loader {
            x: root.metrics.marginX - root.metrics.rowPadding
            y: root.metrics.contentTop
            width: parent.width - root.metrics.marginX - x
            height: root.metrics.contentBottom - y
            // Only the screen that shows builds the lists.
            active: root.visible

            sourceComponent: TimeZonePages {
                shell: root.shell
                metrics: root.metrics
                showsFocus: root.showsFocus
            }
        }
    }

    StepDots {
        x: root.metrics.marginX
        anchors.bottom: parent.bottom
        anchors.bottomMargin: root.metrics.marginBottom + (root.metrics.labelLine - height) / 2
        metrics: root.metrics
        steps: root.shell.firstBootSteps
        step: root.shell.firstBootStep + 1
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
