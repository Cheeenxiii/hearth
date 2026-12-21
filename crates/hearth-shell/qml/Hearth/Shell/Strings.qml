pragma Singleton

import QtQuick
import Hearth.Shell

// Interface strings built from state values.
QtObject {
    function gameCount(count) {
        return count === 1 ? qsTr("1 game") : qsTr("%1 games").arg(count);
    }

    function notice(kind, title) {
        switch (kind) {
        case Shell.Crashed:
            return qsTr("%1 stopped unexpectedly, and your last save is safe").arg(title);
        case Shell.DisplayLost:
            return qsTr("%1 was closed when the display restarted, and its save was kept").arg(title);
        case Shell.SaveFailed:
            return qsTr("%1 was closed because its progress couldn't be saved, perhaps because storage is full").arg(title);
        case Shell.ContentUnreadable:
            return qsTr("%1 can't be read and may be damaged").arg(title);
        case Shell.DisplayFailed:
            return qsTr("%1 couldn't display its picture").arg(title);
        case Shell.StartFailed:
            return qsTr("%1 couldn't start").arg(title);
        case Shell.Unresponsive:
            return qsTr("%1 stopped responding and was closed").arg(title);
        case Shell.CloseFailed:
            return qsTr("%1 couldn't be closed").arg(title);
        case Shell.SleepFailed:
            return qsTr("The console couldn't go to sleep");
        default:
            return "";
        }
    }
}
