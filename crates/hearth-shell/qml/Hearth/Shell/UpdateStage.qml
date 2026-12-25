import QtQuick
import Hearth.Design
import Hearth.Shell

// The steps of a system update, from the version found to the restart.
StageTemplate {
    id: root

    // Whether the focused button is drawn focused.
    required property bool showsFocus

    readonly property int step: shell.updateStep
    readonly property string version: shell.updateVersion
    readonly property int end: shell.updateEnd
    readonly property string search: {
        if (step !== Shell.UpdateStageWaiting)
            return "";
        switch (shell.updateSearch) {
        case Shell.SearchingUpdate:
            return qsTr("Looking for an update online…");
        case Shell.NoNewerUpdate:
            return qsTr("This console is up to date.");
        case Shell.UpdateSearchFailed:
            return qsTr("The console couldn't look for an update online. Try again later.");
        default:
            return "";
        }
    }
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
            switch (end) {
            case Shell.UpdateNotDownloaded:
                return "network";
            case Shell.UpdateNotWritten:
                return "hard-drive";
            default:
                return "usb";
            }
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
            return shell.updateOnline ? qsTr("Keep the console connected to the network until the update is ready.") : qsTr("Keep the USB drive connected until the update is ready.");
        case Shell.UpdateStageReady:
            //: %1 is the version of the system that the update brings.
            return qsTr("Restart to finish. The console restarts with version %1.").arg(version);
        case Shell.UpdateStageStopped:
            return Strings.updateEnd(end);
        default:
            if (shell.updateOnline) {
                if (shell.consoleVersion === "")
                    //: %1 is the version of the system that the update brings.
                    return qsTr("Version %1 is available online. Games, saves and settings are kept.").arg(version);
                //: %1 is the version of the system that the update brings, %2 that of the console.
                return qsTr("Version %1 is available online. This console has version %2. Games, saves and settings are kept.").arg(version).arg(shell.consoleVersion);
            }
            if (shell.consoleVersion === "")
                //: %1 is the version of the system that the update brings.
                return qsTr("Version %1 is on the USB drive. Games, saves and settings are kept.").arg(version);
            //: %1 is the version of the system that the update brings, %2 that of the console.
            return qsTr("Version %1 is on the USB drive. This console has version %2. Games, saves and settings are kept.").arg(version).arg(shell.consoleVersion);
        }
    }
    warning: {
        if (step !== Shell.UpdateStageReady)
            return "";
        if (shell.sessionInstaller.title !== undefined)
            //: %1 is the title of a game that asks questions before it installs.
            return qsTr("Restarting stops installing %1.").arg(shell.sessionInstaller.title);
        if (shell.suspendedGame < 0)
            return "";
        const name = shell.titleName(shell.suspendedGame);
        if (shell.titleIsApp(shell.suspendedGame))
            //: %1 is the title of an app.
            return qsTr("Restarting closes %1.").arg(name);
        //: %1 is the title of a game.
        return qsTr("Restarting closes %1. Progress since the game's last save will be lost.").arg(name);
    }

    Column {
        anchors.verticalCenter: parent.verticalCenter
        width: parent.width
        spacing: root.metrics.space3

        Row {
            width: parent.width
            visible: root.search !== ""
            spacing: root.metrics.iconGap

            Spinner {
                id: spinner

                visible: root.shell.updateSearch === Shell.SearchingUpdate
                metrics: root.metrics
                size: root.metrics.iconRow
                color: Tokens.textTertiary
            }

            UiText {
                // Its first line is level with the spinner.
                topPadding: (spinner.height - root.metrics.bodyLine) / 2
                width: parent.width - (spinner.visible ? spinner.width + parent.spacing : 0)
                metrics: root.metrics
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                text: root.search
            }
        }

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
            text: Strings.percent(Math.max(0, root.shell.updatePercent))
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
