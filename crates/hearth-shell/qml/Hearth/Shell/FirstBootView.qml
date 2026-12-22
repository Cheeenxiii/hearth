pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The first boot: one step per screen, and over the date and time the lists
// of the time zones.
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
    readonly property bool citiesOpen: shell.zoneCity >= 0
    readonly property bool editing: shell.editedField !== Shell.NoField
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
    readonly property real bandHeight: metrics.contentBottom - metrics.contentTop
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        const choose = {
            button: HintBar.Accept,
            label: qsTr("Choose")
        };
        if (editing)
            return [
                {
                    button: HintBar.UpDown,
                    label: qsTr("Adjust")
                },
                {
                    button: HintBar.Back,
                    label: qsTr("Cancel")
                },
                {
                    button: HintBar.Accept,
                    //: Keeps the date or the time as edited.
                    label: qsTr("Keep")
                }
            ];
        if (shell.firstBootHelp)
            return [back];
        switch (clockRow) {
        case Shell.DateRow:
        case Shell.TimeRow:
            return [back,
                {
                    button: HintBar.Accept,
                    //: Starts changing the date or the time.
                    label: qsTr("Edit")
                }
            ];
        case Shell.TimeFormatRow:
            return [back,
                {
                    button: HintBar.LeftRight,
                    label: qsTr("Adjust")
                }
            ];
        case Shell.NextRow:
            return [back,
                {
                    button: HintBar.Accept,
                    //: Goes on to the next step.
                    label: qsTr("Next")
                }
            ];
        }
        switch (shell.firstBootStep) {
        case Shell.LanguageStep:
            return [choose];
        case Shell.ControllerStep:
            {
                const focused = shell.controllers[shell.firstBootFocus];
                if (focused === undefined || focused.responds)
                    return [back, choose];
                return [back,
                    {
                        button: HintBar.Accept,
                        //: Checks that a controller responds.
                        label: qsTr("Check")
                    }
                ];
            }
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

    component CrossFade: Behavior {
        NumberAnimation {
            duration: Tokens.durationSlow
            easing.type: Tokens.easingMove
        }
    }

    component Stage: StageTemplate {
        required property int stage

        anchors.fill: parent
        shell: root.shell
        metrics: root.metrics
        opacity: root.shell.firstBootStep === stage && !root.zonesOpen && !root.shell.firstBootHelp ? 1 : 0
        visible: opacity > 0

        CrossFade on opacity {}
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
            body: qsTr("Choose the language of the console.")

            ChoiceList {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                maxHeight: root.bandHeight
                shell: root.shell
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
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                maxHeight: root.bandHeight
                shell: root.shell
                metrics: root.metrics
                showsFocus: root.showsFocus
                focusIndex: root.shell.firstBootStep === Shell.ControllerStep ? root.shell.firstBootFocus : -1
                checkColor: Tokens.success
                rows: root.shell.controllers.map(controller => ({
                            player: controller.player,
                            //: %1 is the number of a player, from 1.
                            text: qsTr("Controller %L1").arg(controller.player),
                            detail: [controller.name, root.connectionName(controller.connection)].filter(part => part !== "").join(" · "),
                            //: The controller works: its button was pressed.
                            value: controller.responds ? qsTr("Responds") : "",
                            checked: controller.responds
                        }))
            }
        }

        Stage {
            stage: Shell.DateAndTimeStep
            title: qsTr("Date and time")
            body: qsTr("Set the clock of the console.")

            Column {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width

                MenuRow {
                    width: parent.width
                    metrics: root.metrics
                    text: qsTr("Time zone")
                    value: Strings.timeZone(root.shell, WallClock.today)
                    opensPage: true
                    focused: root.clockRow === Shell.TimeZoneRow && root.showsFocus
                }

                ClockRow {
                    width: parent.width
                    metrics: root.metrics
                    text: qsTr("Date")
                    value: WallClock.fullDate
                    focused: root.clockRow === Shell.DateRow && root.showsFocus
                    editing: root.editing
                    parts: {
                        const [day, month, year] = root.shell.editedValues;
                        return day === undefined ? [] : [
                            {
                                text: String(day),
                                edited: root.shell.editedField === Shell.DayField
                            },
                            {
                                text: Qt.locale().monthName(month - 1),
                                edited: root.shell.editedField === Shell.MonthField
                            },
                            {
                                text: String(year),
                                edited: root.shell.editedField === Shell.YearField
                            }
                        ];
                    }
                }

                ClockRow {
                    width: parent.width
                    metrics: root.metrics
                    text: qsTr("Time")
                    value: WallClock.time
                    focused: root.clockRow === Shell.TimeRow && root.showsFocus
                    editing: root.editing
                    parts: {
                        const [, , , hour, minute] = root.shell.editedValues;
                        if (hour === undefined)
                            return [];
                        const twelve = root.shell.twelveHour;
                        const time = [
                            {
                                text: twelve ? String((hour + 11) % 12 + 1) : String(hour).padStart(2, "0"),
                                edited: root.shell.editedField === Shell.HourField
                            },
                            {
                                text: ":",
                                edited: false
                            },
                            {
                                text: String(minute).padStart(2, "0"),
                                edited: root.shell.editedField === Shell.MinuteField
                            }
                        ];
                        return twelve ? [...time,
                            {
                                text: hour < 12 ? Qt.locale().amText : Qt.locale().pmText,
                                edited: false
                            }
                        ] : time;
                    }
                }

                MenuRow {
                    width: parent.width
                    metrics: root.metrics
                    text: qsTr("Time format")
                    value: root.shell.twelveHour ? qsTr("12-hour") : qsTr("24-hour")
                    focused: root.clockRow === Shell.TimeFormatRow && root.showsFocus
                }

                Item {
                    width: 1
                    height: root.metrics.space5
                }

                PillButton {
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
            body: qsTr("You can change it later in Settings\u00a0›\u00a0Display.")

            ChoiceList {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                maxHeight: root.bandHeight
                shell: root.shell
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
            stage: Shell.GamesStep
            title: qsTr("Your games")
            body: qsTr("Copy your games to a USB drive, then plug it into the console. Hearth offers to import them.")

            Column {
                id: buttons

                // As wide as the longest label asks.
                readonly property real buttonWidth: Math.min(parent.width, Math.max(...Array.from(children).map(button => button.implicitWidth)))

                anchors.verticalCenter: parent.verticalCenter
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

        ImportHelp {
            anchors.fill: parent
            shell: root.shell
            metrics: root.metrics
            opacity: root.shell.firstBootHelp ? 1 : 0
            visible: opacity > 0

            CrossFade on opacity {}
        }

        ZonePage {
            anchors.fill: parent
            shell: root.shell
            metrics: root.metrics
            title: qsTr("Time zone")
            rows: root.shell.zoneRegions.map(region => ({
                        text: Strings.zoneRegion(region)
                    }))
            focusIndex: root.shell.zoneRegion
            showsFocus: root.showsFocus
            opacity: root.zonesOpen && !root.citiesOpen ? 1 : 0
            visible: opacity > 0

            CrossFade on opacity {}
        }

        ZonePage {
            // Kept while the page fades out.
            property int region

            Binding on region {
                when: root.zonesOpen
                value: root.shell.zoneRegions[root.shell.zoneRegion] ?? -1
                restoreMode: Binding.RestoreNone
            }

            anchors.fill: parent
            shell: root.shell
            metrics: root.metrics
            title: Strings.zoneRegion(region)
            rows: root.shell.zoneCities.map((city, i) => ({
                        text: city.name,
                        value: Strings.offset(city.offset),
                        checked: i === root.shell.zoneCurrentCity
                    }))
            focusIndex: root.shell.zoneCity
            showsFocus: root.showsFocus
            opacity: root.citiesOpen ? 1 : 0
            visible: opacity > 0

            CrossFade on opacity {}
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

    // A row whose value is edited in place.
    component ClockRow: Item {
        id: row

        required property Metrics metrics
        property alias text: atRest.text
        property alias value: atRest.value
        property alias parts: edited.parts
        property bool focused: false
        property bool editing: false

        height: (edited.visible ? edited : atRest).implicitHeight

        MenuRow {
            id: atRest

            width: row.width
            metrics: row.metrics
            cycles: false
            focused: row.focused
            visible: !edited.visible
        }

        EditedRow {
            id: edited

            width: row.width
            metrics: row.metrics
            text: atRest.text
            visible: row.focused && row.editing
        }
    }
}
