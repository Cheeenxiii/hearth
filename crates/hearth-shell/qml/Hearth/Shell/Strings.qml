pragma Singleton

import QtQuick
import Hearth.Shell

// Interface strings built from state values.
QtObject {
    readonly property string muted: qsTr("Muted")

    function gameCount(count) {
        return count === 1 ? qsTr("1 game") : qsTr("%1 games").arg(count);
    }

    // Hours and minutes: "12 h 40 min", "1 h 02 min", "47 min".
    function duration(seconds) {
        const hours = Math.floor(seconds / 3600);
        const minutes = Math.floor(seconds / 60) % 60;
        return hours > 0 ? qsTr("%1 h %2 min").arg(hours).arg(String(minutes).padStart(2, "0")) : qsTr("%1 min").arg(minutes);
    }

    // A size in decimal units, as drives are sold: "384 KB", "540 MB",
    // "1.3 GB".
    function size(bytes) {
        const units = [qsTr("%1 KB"), qsTr("%1 MB"), qsTr("%1 GB"), qsTr("%1 TB")];
        let value = Math.max(0, bytes) / 1000;
        let unit = 0;
        while (value >= 999.5 && unit < units.length - 1) {
            value /= 1000;
            ++unit;
        }
        const digits = unit > 1 && value < 99.95 ? 1 : 0;
        return units[unit].arg(value.toFixed(digits));
    }

    function importFailure(reason) {
        switch (reason) {
        case Shell.DamagedFile:
            return qsTr("Damaged file");
        case Shell.NeedsNewerHearth:
            return qsTr("Needs a newer Hearth");
        case Shell.UnreadableFile:
            return qsTr("Couldn't be read");
        case Shell.NoSpace:
            return qsTr("Not enough space");
        case Shell.NotCopied:
            return qsTr("Couldn't be copied");
        default:
            return qsTr("Not a recognised game");
        }
    }

    // Why an update stopped; empty for one that did not.
    function updateEnd(end) {
        switch (end) {
        case Shell.UpdateDriveRemoved:
            return qsTr("The USB drive was removed. This console is unchanged.");
        case Shell.UpdateFilesDamaged:
            return qsTr("The update on this USB drive is damaged. This console is unchanged.");
        case Shell.UpdateNotWritten:
            return qsTr("The update couldn't be written. This console is unchanged.");
        default:
            return "";
        }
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

    function interfaceSize(size) {
        switch (size) {
        case Shell.LargeSize:
            return qsTr("Large");
        case Shell.LargerSize:
            return qsTr("Larger");
        default:
            return qsTr("Standard");
        }
    }

    // Of a delay before the console acts by itself; 0 is never.
    function delay(minutes) {
        if (minutes === 0)
            return qsTr("Never");
        return minutes < 60 ? qsTr("%1 min").arg(minutes) : qsTr("%1 h").arg(minutes / 60);
    }

    function picture(picture) {
        switch (picture) {
        case Shell.SoftPicture:
            return qsTr("Soft");
        case Shell.OriginalPicture:
            return qsTr("Original screen");
        default:
            return qsTr("Sharp");
        }
    }

    function surround(surround) {
        return surround === Shell.BlurredPicture ? qsTr("Blurred picture") : qsTr("Black bars");
    }

    // What closing the open game loses.
    function lostByClosing(saveError, name) {
        switch (saveError) {
        case Shell.StorageFull:
            return qsTr("%1 couldn't save because storage is full. Progress since its last successful save will be lost.").arg(name);
        case Shell.OtherSaveError:
            return qsTr("%1 couldn't save. Progress since its last successful save will be lost.").arg(name);
        default:
            return qsTr("Progress since the game's last save will be lost.");
        }
    }

    // `name` is the game's title, the display's name or a version; `count` and `others`
    // are games.
    function notice(kind, name, count, others) {
        switch (kind) {
        case Shell.GamesToImport:
            return count > 0 ? qsTr("USB drive connected · %1 to import").arg(gameCount(count)) : qsTr("USB drive connected · no new games");
        case Shell.NoGamesFound:
            return qsTr("USB drive connected · no games found");
        case Shell.DriveUnreadable:
            return qsTr("This USB drive can't be read");
        case Shell.DriveRemoved:
            return qsTr("USB drive removed");
        case Shell.RemovedDuringImport:
            return qsTr("USB drive removed · %1 of %2 imported").arg(count).arg(gameCount(others));
        case Shell.ImportFinished:
            {
                const imported = count > 0 ? qsTr("%1 imported").arg(gameCount(count)) : qsTr("No games imported");
                return others > 0 ? qsTr("%1 · %2 not imported").arg(imported).arg(others) : imported;
            }
        case Shell.NotEnoughSpace:
            return qsTr("Not enough space for these games");
        case Shell.NothingSelected:
            return qsTr("Turn on a game to import it");
        case Shell.WaitForImport:
            return qsTr("Wait until the import finishes");
        case Shell.WaitForUpdate:
            return qsTr("Wait until the update finishes");
        case Shell.UpdateFound:
            return qsTr("Version %1 is on the USB drive, ready to install from Settings > System").arg(name);
        case Shell.UpdateDamaged:
            return qsTr("The update on this USB drive is damaged");
        case Shell.UpdateReady:
            return qsTr("The system update is ready: restart to finish");
        case Shell.UpdateStopped:
            return qsTr("The system update stopped, and this console is unchanged");
        case Shell.Updated:
            return qsTr("Updated to version %1").arg(name);
        case Shell.RolledBack:
            return qsTr("The update to version %1 didn't start, so this console is back on the version before it").arg(name);
        case Shell.Crashed:
            return qsTr("%1 stopped unexpectedly, and your last save is safe").arg(name);
        case Shell.CrashedUnwatched:
            return qsTr("%1 stopped unexpectedly").arg(name);
        case Shell.DisplayLost:
            return qsTr("%1 was closed when the display restarted, and its save was kept").arg(name);
        case Shell.SaveFailed:
            return qsTr("%1 was closed because its progress couldn't be saved, perhaps because storage is full").arg(name);
        case Shell.NotSavedStorageFull:
            return qsTr("Couldn't save %1: storage is full, so keep the game open and free some space").arg(name);
        case Shell.NotSaved:
            return qsTr("%1 couldn't save").arg(name);
        case Shell.ClosedUnsaved:
            return qsTr("%1 closed without saving its latest progress").arg(name);
        case Shell.CrashedUnsaved:
            return qsTr("%1 stopped unexpectedly, and its latest progress couldn't be saved").arg(name);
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
        case Shell.ResetFailed:
            return qsTr("The console couldn't be reset");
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
