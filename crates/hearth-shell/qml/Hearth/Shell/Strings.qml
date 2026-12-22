pragma Singleton

import QtQuick
import Hearth.Shell

// Interface strings built from state values.
QtObject {
    readonly property string muted: qsTr("Muted")
    readonly property string cancel: qsTr("Cancel")
    readonly property string close: qsTr("Close")
    readonly property string enterName: qsTr("Enter a name")

    function gameCount(count) {
        return count === 1 ? qsTr("1 game") : qsTr("%1 games").arg(count);
    }

    // Hours and minutes: "12 h 40 min", "1 h 02 min", "47 min".
    function duration(seconds) {
        const hours = Math.floor(seconds / 3600);
        const minutes = Math.floor(seconds / 60) % 60;
        return hours > 0 ? qsTr("%1 h %2 min").arg(hours).arg(String(minutes).padStart(2, "0")) : qsTr("%1 min").arg(minutes);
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

    function entryTitle(subject) {
        return subject === TextEntryView.Password ? qsTr("Password") : qsTr("Name");
    }

    // What a key of the on-screen keyboard reads when it is not a character.
    // Empty for a key that shows an icon.
    function keyWord(kind, symbols) {
        switch (kind) {
        case TextEntryView.PageKey:
            return symbols ? qsTr("abc") : qsTr("#+=");
        case TextEntryView.SpaceKey:
            return qsTr("Space");
        case TextEntryView.DoneKey:
            return qsTr("Done");
        default:
            return "";
        }
    }

    // The spoken name of a key that is not a character.
    function keyName(kind, shift, symbols, revealed) {
        switch (kind) {
        case TextEntryView.BackspaceKey:
            return qsTr("Backspace");
        case TextEntryView.ShiftKey:
            return shift === TextEntryView.ShiftLock ? qsTr("Shift, locked") : shift === TextEntryView.ShiftOnce ? qsTr("Shift, on") : qsTr("Shift");
        case TextEntryView.PageKey:
            return symbols ? qsTr("Letters") : qsTr("Symbols");
        case TextEntryView.LeftKey:
            return qsTr("Caret left");
        case TextEntryView.RightKey:
            return qsTr("Caret right");
        case TextEntryView.RevealKey:
            return revealed ? qsTr("Hide password") : qsTr("Show password");
        default:
            return keyWord(kind, symbols);
        }
    }

    // Why a text that is too short cannot be given back.
    function atLeast(count) {
        return count === 1 ? qsTr("At least 1 character") : qsTr("At least %1 characters").arg(count);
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

    // `name` is the game's title or the display's name.
    function notice(kind, name) {
        switch (kind) {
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
