import QtQuick
import Hearth.Design
import Hearth.Shell

// Settings > System > System update: the version of the console, and the row
// that leads to the update there is, if any.
Column {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the row is drawn focused.
    required property bool showsFocus
    readonly property bool applying: shell.updatePercent >= 0
    readonly property bool hasRow: shell.updateRow !== Shell.NoUpdateRow

    spacing: metrics.space4

    UiText {
        x: root.metrics.rowPadding
        height: root.metrics.headingLine
        metrics: root.metrics
        textStyle: UiText.Heading
        text: qsTr("System update")
    }

    Column {
        width: parent.width

        MenuRow {
            width: root.width
            visible: root.shell.consoleVersion !== ""
            metrics: root.metrics
            text: qsTr("Version")
            value: root.shell.consoleVersion
            cycles: false
        }

        MenuRow {
            width: root.width
            visible: root.hasRow
            metrics: root.metrics
            text: {
                if (root.shell.updateRow === Shell.RestartRow)
                    return qsTr("Restart");
                //: %1 is the version of the system that the update brings.
                return qsTr("Install version %1").arg(root.shell.updateVersion);
            }
            opensPage: true
            focused: root.showsFocus
        }
    }

    ProgressBar {
        x: root.metrics.rowPadding
        width: parent.width - 2 * x
        visible: root.applying
        metrics: root.metrics
        share: root.shell.updatePercent / 100
    }

    UiText {
        x: root.metrics.rowPadding
        width: parent.width - 2 * x
        metrics: root.metrics
        textStyle: UiText.Label
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: {
            const end = Strings.updateEnd(root.shell.updateEnd);
            if (root.applying)
                return qsTr("Keep the USB drive connected until the update is ready.");
            if (root.shell.updateEnd === Shell.ReadyToRestart)
                return qsTr("Ready, restart to finish");
            if (end !== "")
                return qsTr("Update stopped") + "\n" + end;
            if (root.shell.updateDamaged)
                return Strings.updateEnd(Shell.UpdateFilesDamaged);
            return root.hasRow ? "" : qsTr("Plug in a USB drive that holds an update.");
        }
    }
}
