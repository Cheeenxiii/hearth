import QtQuick
import Hearth.Design
import Hearth.Shell

// The steps of a system update, from the version found to the restart.
StageTemplate {
    id: root

    // Whether the focused button is drawn focused.
    required property bool showsFocus

    // The step, its version and its failure show until the stage has faded out.
    property int step: Shell.UpdateStageWaiting
    property string version
    property int end: Shell.NoEnd
    readonly property var labels: {
        switch (step) {
        case Shell.UpdateStageFound:
            //: The button that installs the update.
            return [qsTr("Update"), qsTr("Later")];
        case Shell.UpdateStageReady:
            return [qsTr("Restart"), qsTr("Later")];
        case Shell.UpdateStageStopped:
            //: Closes a screen that has nothing more to do.
            return [qsTr("OK")];
        default:
            return [];
        }
    }
    readonly property var hints: {
        if (shell.requestPending)
            return [];
        const back = {
            button: HintBar.Back,
            label: labels.length === 0 ? qsTr("Back") : labels[labels.length - 1]
        };
        // A on the last button reads the same as B.
        return shell.settingsPageFocus !== 0 || labels.length < 2 ? [back] : [back,
            {
                button: HintBar.Accept,
                label: labels[0]
            }
        ];
    }

    // What the stage waits for, or the subject of the failure.
    icon: {
        switch (step) {
        case Shell.UpdateStageWaiting:
            return "usb";
        case Shell.UpdateStageStopped:
            return end === Shell.UpdateNotWritten ? "hard-drive" : "usb";
        default:
            return "";
        }
    }
    title: {
        switch (step) {
        case Shell.UpdateStageApplying:
            return qsTr("Updating");
        case Shell.UpdateStageReady:
            return qsTr("Update ready");
        case Shell.UpdateStageStopped:
            return qsTr("Update stopped");
        default:
            return qsTr("System update");
        }
    }
    body: {
        switch (step) {
        case Shell.UpdateStageWaiting:
            if (shell.updateDamaged)
                return Strings.updateEnd(Shell.UpdateFilesDamaged);
            if (shell.consoleVersion === "")
                return qsTr("Plug in a USB drive that holds an update.");
            //: %1 is the version of the system of the console.
            return qsTr("Plug in a USB drive that holds an update. This console has version %1.").arg(shell.consoleVersion);
        case Shell.UpdateStageApplying:
            return qsTr("Keep the USB drive connected until the update is ready.");
        case Shell.UpdateStageReady:
            //: %1 is the version of the system that the update brings.
            return qsTr("Restart to finish. The console restarts with version %1.").arg(version);
        case Shell.UpdateStageStopped:
            return Strings.updateEnd(end);
        default:
            if (shell.consoleVersion === "")
                //: %1 is the version of the system that the update brings.
                return qsTr("Version %1 is on the USB drive. Games, saves and settings are kept.").arg(version);
            //: %1 is the version of the system that the update brings, %2 that of the console.
            return qsTr("Version %1 is on the USB drive. This console has version %2. Games, saves and settings are kept.").arg(version).arg(shell.consoleVersion);
        }
    }
    warning: {
        if (step !== Shell.UpdateStageReady || shell.suspendedGame < 0)
            return "";
        //: %1 is the title of a game.
        return qsTr("Restarting closes %1. Progress since the game's last save will be lost.").arg(shell.titleName(shell.suspendedGame));
    }

    Binding on step {
        when: root.shell.updateStep !== Shell.NoUpdateStep
        value: root.shell.updateStep
        restoreMode: Binding.RestoreNone
    }

    Binding on version {
        when: root.shell.updateStep !== Shell.NoUpdateStep
        value: root.shell.updateVersion
        restoreMode: Binding.RestoreNone
    }

    Binding on end {
        when: root.shell.updateStep !== Shell.NoUpdateStep
        value: root.shell.updateEnd
        restoreMode: Binding.RestoreNone
    }

    Column {
        anchors.verticalCenter: parent.verticalCenter
        width: parent.width
        spacing: root.metrics.space3

        ProgressBar {
            width: parent.width
            visible: root.step === Shell.UpdateStageApplying
            metrics: root.metrics
            share: Math.max(0, root.shell.updatePercent) / 100
        }

        UiText {
            visible: root.step === Shell.UpdateStageApplying
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.textSecondary
            font.features: {
                "tnum": 1
            }
            //: %L1 is how much of the update is written, from 0 to 100.
            text: qsTr("%L1 %").arg(Math.max(0, root.shell.updatePercent))
        }

        ButtonStack {
            readonly property bool needsCharger: root.step === Shell.UpdateStageFound && root.shell.updateNeedsCharger

            width: parent.width
            metrics: root.metrics
            labels: root.labels
            focusIndex: root.showsFocus ? root.shell.settingsPageFocus : -1
            held: root.shell.requestPending
            firstHeld: needsCharger || root.step === Shell.UpdateStageReady && root.shell.writing
            reason: needsCharger ? qsTr("Connect the charger to update.") : ""
        }
    }
}
