import QtQuick
import Hearth.Design
import Hearth.Shell

// Copies pictures to a USB drive, then tells how it went and whether the drive
// can be removed.
DialogTemplate {
    id: root

    readonly property int progress: shell.albumCopyState
    readonly property bool stopping: progress === Shell.CopyStopping
    readonly property bool running: progress === Shell.CopyRunning || stopping
    readonly property string button: {
        if (stopping)
            return qsTr("Stopping…");
        //: A button: stops the copy.
        return running ? qsTr("Stop") : qsTr("OK");
    }
    readonly property string title: {
        switch (progress) {
        case Shell.CopyRunning:
        case Shell.CopyStopping:
            return qsTr("Copying %Ln pictures", "", shell.albumCopyPictures);
        case Shell.CopyDone:
            return Strings.picturesCopied(shell.albumCopyPictures);
        case Shell.CopyStopped:
            return qsTr("Copy stopped");
        case Shell.CopyDriveBusy:
            return qsTr("The drive is in use");
        case Shell.CopyDriveReadOnly:
            return qsTr("The drive can't be written to");
        case Shell.CopyDriveFull:
            return qsTr("Not enough space on the drive");
        case Shell.CopyDriveRemoved:
            return qsTr("The drive was removed");
        default:
            return qsTr("The pictures couldn't be copied");
        }
    }
    readonly property string body: {
        if (running)
            return qsTr("Keep the drive connected.");
        const parts = [];
        switch (progress) {
        case Shell.CopyDone:
            break;
        case Shell.CopyDriveBusy:
            parts.push(qsTr("Wait a moment, then try again."));
            break;
        case Shell.CopyDriveReadOnly:
            parts.push(qsTr("It may be locked, or of a kind that the console can't write to."));
            break;
        case Shell.CopyDriveRemoved:
            parts.push(qsTr("The pictures are still in the album. Connect the drive again to copy the rest."));
            break;
        case Shell.CopyDriveFull:
        case Shell.CopyStopped:
            parts.push(qsTr("The pictures already copied are on the drive."));
            break;
        default:
            parts.push(qsTr("They are still in the album."));
        }
        if (shell.albumDriveInUse)
            parts.push(qsTr("The drive is still in use: turn the console off before you remove it."));
        else if (progress !== Shell.CopyDriveRemoved)
            parts.push(qsTr("You can remove the drive."));
        return parts.join(" ");
    }

    shown: shell.homeDialog === Shell.CopyPicturesDialog
    // A on OK reads the same as B.
    hints: {
        const back = {
            button: HintBar.Back,
            label: running ? qsTr("Back") : button
        };
        return running && !stopping ? [back,
            {
                button: HintBar.Accept,
                label: button
            }
        ] : [back];
    }

    Column {
        width: parent.width
        spacing: root.metrics.space3

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Title
            wrapMode: Text.Wrap
            text: root.title
        }

        UiText {
            width: parent.width
            metrics: root.metrics
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
            text: root.body
        }
    }

    Column {
        visible: root.running
        width: parent.width
        spacing: root.metrics.space3

        ProgressBar {
            width: parent.width
            metrics: root.metrics
            share: root.shell.albumCopyBytes > 0 ? root.shell.albumCopiedBytes / root.shell.albumCopyBytes : -1
            reducedMotion: root.shell.reducedMotion
        }

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.textSecondary
            font.features: {
                "tnum": 1
            }
            text: root.shell.albumCopyBytes > 0 ? Strings.copied(root.shell.albumCopiedBytes, root.shell.albumCopyBytes) : qsTr("Getting the drive ready")
        }
    }

    DialogButtons {
        width: parent.width
        metrics: root.metrics
        labels: [root.button]
        held: root.stopping
        focusIndex: root.active ? 0 : -1
    }
}
