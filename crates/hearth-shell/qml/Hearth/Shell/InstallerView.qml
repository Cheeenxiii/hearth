pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The installer: the language, the internal drive to erase, then the
// installation.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused element is drawn focused.
    required property bool showsFocus
    // Whether the screen has the focus, and its edges answer.
    property bool active: false

    readonly property string chosenDisk: {
        const disk = shell.installerDisks[shell.installerChosen];
        return disk ? diskName(disk) : "";
    }
    readonly property var hints: {
        if (shell.requestPending)
            return [];
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        const accept = label => ({
                    button: HintBar.Accept,
                    label: label
                });
        const focus = shell.installerFocus;
        switch (shell.installerStep) {
        case Shell.InstallerLanguage:
            return [accept(qsTr("Choose"))];
        case Shell.InstallerDisk:
            return [back, accept(focus < shell.installerDisks.length ? qsTr("Choose") : qsTr("Install"))];
        case Shell.InstallerNoDisk:
            return [back, accept(qsTr("Power off"))];
        case Shell.InstallerDone:
            return [accept(qsTr("Power off"))];
        case Shell.InstallerFailed:
            return [back, accept(focus === 0 ? qsTr("Try again") : qsTr("Power off"))];
        default:
            return [];
        }
    }

    function modelName(disk) {
        return disk.model || qsTr("Internal storage");
    }

    function diskName(disk) {
        return modelName(disk) + " · " + Strings.size(disk.size);
    }

    component Stage: StageTemplate {
        id: stage

        required property int stage

        anchors.fill: parent
        shell: root.shell
        metrics: root.metrics
        active: root.active && root.shell.installerStep === stage.stage
        opacity: root.shell.installerStep === stage.stage ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    component Buttons: Column {
        id: buttons

        required property int stage
        required property var labels
        // The focus of the first one.
        property int firstFocus: 0

        spacing: root.metrics.space3

        Repeater {
            model: buttons.labels

            delegate: PillButton {
                required property int index
                required property string modelData

                width: root.metrics.buttonStackWidth
                metrics: root.metrics
                text: modelData
                focused: root.showsFocus && root.shell.installerStep === buttons.stage && root.shell.installerFocus === buttons.firstFocus + index
                held: root.shell.requestPending
            }
        }
    }

    Stage {
        stage: Shell.InstallerLanguage
        step: 1
        title: qsTr("Language")
        body: qsTr("Choose the language of the console.")

        ChoiceList {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            maxHeight: root.metrics.contentBottom - root.metrics.contentTop
            shell: root.shell
            metrics: root.metrics
            showsFocus: root.showsFocus
            focusIndex: root.shell.installerStep === Shell.InstallerLanguage ? root.shell.installerFocus : -1
            rows: root.shell.languages.map(name => ({
                        text: name
                    }))
        }
    }

    Stage {
        stage: Shell.InstallerDisk
        step: 2
        title: qsTr("Install Hearth")
        body: qsTr("Hearth will be installed on this console's internal storage. Everything on it will be erased, including any other system.")

        Column {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            spacing: root.metrics.space5

            ChoiceList {
                id: disks

                width: parent.width
                maxHeight: root.metrics.contentBottom - root.metrics.contentTop - install.height - parent.spacing
                shell: root.shell
                metrics: root.metrics
                showsFocus: root.showsFocus
                focusIndex: root.shell.installerStep === Shell.InstallerDisk && root.shell.installerFocus < rows.length ? root.shell.installerFocus : -1
                // The only drive is not a choice.
                checkColor: rows.length > 1 ? Tokens.textPrimary : Tokens.textSecondary
                rows: root.shell.installerDisks.map((disk, i) => ({
                            icon: "hard-drive",
                            text: root.modelName(disk),
                            value: Strings.size(disk.size),
                            checked: i === root.shell.installerChosen
                        }))
            }

            Buttons {
                id: install

                stage: Shell.InstallerDisk
                //: The button that installs the system.
                labels: [qsTr("Install")]
                firstFocus: disks.rows.length
            }
        }
    }

    Stage {
        stage: Shell.InstallerNoDisk
        step: 2
        icon: "hard-drive"
        title: qsTr("Install Hearth")
        body: qsTr("No internal storage large enough was found. Hearth needs at least 32\u00a0GB.")

        Buttons {
            anchors.verticalCenter: parent.verticalCenter
            stage: Shell.InstallerNoDisk
            labels: [qsTr("Power off")]
        }
    }

    Stage {
        id: writing

        stage: Shell.InstallerWriting
        step: 2
        title: qsTr("Installing")
        body: qsTr("Keep the USB drive connected and the console turned on.")

        // Kept while the step fades out.
        property int percent: 0

        Binding on percent {
            when: root.shell.installerStep === Shell.InstallerWriting
            value: root.shell.installerPercent
            restoreMode: Binding.RestoreNone
        }

        Column {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            spacing: root.metrics.space3

            ProgressBar {
                width: parent.width
                metrics: root.metrics
                share: writing.percent / 100
            }

            UiText {
                metrics: root.metrics
                textStyle: UiText.Label
                color: Tokens.textSecondary
                font.features: {
                    "tnum": 1
                }
                //: %L1 is how much of the system is written, from 0 to 100.
                text: qsTr("%L1 %").arg(writing.percent)
            }
        }
    }

    Stage {
        stage: Shell.InstallerDone
        step: 3
        title: qsTr("Installation complete")
        body: qsTr("Power off the console, remove the USB drive, then turn the console on.")

        Buttons {
            anchors.verticalCenter: parent.verticalCenter
            stage: Shell.InstallerDone
            labels: [qsTr("Power off")]
        }
    }

    Stage {
        stage: Shell.InstallerFailed
        step: 2
        icon: "hard-drive"
        title: qsTr("Installation failed")
        body: qsTr("The internal storage couldn't be written.")

        Buttons {
            anchors.verticalCenter: parent.verticalCenter
            stage: Shell.InstallerFailed
            labels: [qsTr("Try again"), qsTr("Power off")]
        }
    }
}
