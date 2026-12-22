pragma Singleton

import QtQuick
import Hearth.Shell

// Interface strings built from state values.
QtObject {
    function gameCount(count) {
        return count === 1 ? qsTr("1 game") : qsTr("%1 games").arg(count);
    }

    function percent(value) {
        return qsTr("%1%").arg(value);
    }

    function duration(minutes) {
        const hours = Math.floor(minutes / 60);
        const rest = minutes % 60;
        return hours > 0 ? qsTr("%1 h %2 min").arg(hours).arg(String(rest).padStart(2, "0")) : qsTr("%1 min").arg(rest);
    }

    // Which screens are on beside an external display.
    function displayMode(mode) {
        switch (mode) {
        case Shell.ExternalScreen:
            return qsTr("External");
        case Shell.ThisScreen:
            return qsTr("This screen");
        case Shell.BothScreens:
            return qsTr("Both");
        default:
            return "";
        }
    }

    // `name` is the game's title or the display's name.
    function notice(kind, name) {
        switch (kind) {
        case Shell.Crashed:
            return qsTr("%1 stopped unexpectedly, and your last save is safe").arg(name);
        case Shell.DisplayLost:
            return qsTr("%1 was closed when the display restarted, and its save was kept").arg(name);
        case Shell.SaveFailed:
            return qsTr("%1 was closed because its progress couldn't be saved, perhaps because storage is full").arg(name);
        case Shell.ContentUnreadable:
            return qsTr("%1 can't be read and may be damaged").arg(name);
        case Shell.DisplayFailed:
            return qsTr("%1 couldn't display its picture").arg(name);
        case Shell.StartFailed:
            return qsTr("%1 couldn't start").arg(name);
        case Shell.Unresponsive:
            return qsTr("%1 stopped responding and was closed").arg(name);
        case Shell.CloseFailed:
            return qsTr("%1 couldn't be closed").arg(name);
        case Shell.SleepFailed:
            return qsTr("The console couldn't go to sleep");
        case Shell.RestartFailed:
            return qsTr("The console couldn't restart");
        case Shell.PowerOffFailed:
            return qsTr("The console couldn't power off");
        case Shell.NowOnThisScreen:
            return qsTr("Now showing on this screen");
        case Shell.NowOnExternalScreen:
            return qsTr("Now showing on the external display");
        case Shell.NowOnDisplay:
            return qsTr("Now showing on %1").arg(name);
        case Shell.SwitchFailed:
            return qsTr("The console couldn't switch screens");
        default:
            return "";
        }
    }
}
