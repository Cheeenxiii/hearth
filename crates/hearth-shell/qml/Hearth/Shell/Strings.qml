pragma Singleton

import QtQuick
import Hearth.Design
import Hearth.Shell

// Interface strings built from state values.
QtObject {
    id: root

    // In percent; empty while there is nothing to adjust.
    function level(percent, muted) {
        if (percent < 0)
            return "";
        return muted ? root.muted : String(percent);
    }

    //: In place of the volume while the sound is off.
    readonly property string muted: qsTr("Muted")
    readonly property string cancel: qsTr("Cancel")
    //: Closes the on-screen keyboard, over a program.
    readonly property string close: qsTr("Close")
    //: The name of a player who chose none: %1 is a number, from 1.
    readonly property string defaultName: qsTr("Profile %1")
    readonly property string enterName: qsTr("Enter a name")
    //: Beside the button that types: held on a letter, it shows its accented forms.
    readonly property string holdForAccents: qsTr("Hold for accents")

    //: Closes the questions that a game asks before it installs, which gives up installing it.
    readonly property string stopInstalling: qsTr("Stop installing")

    function gameCount(count) {
        return qsTr("%Ln games", "", count);
    }

    function titleCount(games, apps) {
        if (apps === 0)
            return gameCount(games);
        if (games === 0)
            return qsTr("%Ln apps", "", apps);
        //: %Ln counts the games and the apps on the console together.
        return qsTr("%Ln games and apps", "", games + apps);
    }

    // The name the player chose for a profile, or the one it has by default.
    function profileName(profile) {
        return profile.number > 0 ? defaultName.arg(profile.number) : profile.name;
    }

    // Hours and minutes: "12 h 40 min", "1 h 02 min", "47 min".
    function duration(seconds) {
        const hours = Math.floor(seconds / 3600);
        const minutes = Math.floor(seconds / 60) % 60;
        if (hours === 0) {
            //: A length of time under an hour, in minutes: "47 min".
            return qsTr("%1 min").arg(minutes);
        }
        //: A length of play: %1 hours and %2 minutes, always two digits, "12 h 05 min".
        return qsTr("%L1 h %2 min").arg(hours).arg(String(minutes).padStart(2, "0"));
    }

    // "1.4 GB", "384 KB": decimal units, one decimal under 100 unless it is
    // zero.
    function size(bytes) {
        const units = [
            //: A size in kilobytes, of 1000 bytes: "384 KB".
            qsTr("%1 KB"),
            //: A size in megabytes: "36 MB".
            qsTr("%1 MB"),
            //: A size in gigabytes: "1.4 GB".
            qsTr("%1 GB"),
            //: A size in terabytes: "1.8 TB".
            qsTr("%1 TB")
        ];
        let unit = 0;
        let value = Math.max(0.1, bytes / 1000);
        while (value >= 999.5 && unit < units.length - 1) {
            value /= 1000;
            unit += 1;
        }
        const decimals = value < 99.95 && Math.round(value * 10) % 10 !== 0 ? 1 : 0;
        return units[unit].arg(value.toLocaleString(Qt.locale(), "f", decimals));
    }

    // 100 only once all is done.
    function wholePercent(done, total) {
        return total > 0 ? Math.floor(100 * done / total) : 0;
    }

    // How much of a transfer is done.
    function share(done, total) {
        return percent(wholePercent(done, total));
    }

    // How many games and apps a drive brings from recipes.
    function toInstall(count) {
        //: Games and apps on a USB drive that the console can install.
        return qsTr("%Ln to install", "", count);
    }

    // Where an import comes from.
    function drive(label) {
        //: Where a transfer comes from: %1 is the name of the USB drive.
        return label !== "" ? qsTr("USB drive “%1”").arg(label) : qsTr("USB drive");
    }

    // Whether a transfer goes on only once the player does something.
    function transferNeedsPlayer(state) {
        return state >= Shell.TransferNeedsFiles;
    }

    // What becomes of a transfer, as `ShellController.transfers` has it.
    function transferState(transfer) {
        switch (transfer.state) {
        case Shell.TransferWaiting:
            //: A download that waits for the one before it.
            return qsTr("Waiting");
        case Shell.TransferWaitingForNetwork:
            return qsTr("Waiting for the network");
        case Shell.TransferPaused:
            //: A download that the player paused; %1 is the percentage done.
            return qsTr("Paused · %1").arg(share(transfer.copied, transfer.total));
        case Shell.TransferInstalling:
            return qsTr("Installing");
        case Shell.TransferNeedsFiles:
            //: Another set of files than those that the player chose is needed to go on.
            return qsTr("Needs other files");
        case Shell.TransferNeedsDrive:
            return qsTr("Needs the drive it was asked from");
        case Shell.TransferNeedsGamesDrive:
            //: The drive that keeps games, where a transfer goes.
            return qsTr("Needs the drive where it goes");
        case Shell.TransferDamaged:
            return qsTr("Damaged file");
        case Shell.TransferTooLarge:
            return qsTr("Not enough space");
        case Shell.TransferTooRecent:
            return qsTr("Needs a newer Hearth");
        case Shell.TransferDriveUnreadable:
            return qsTr("The drive can't be read");
        case Shell.TransferNotPrepared:
            return qsTr("Couldn't be prepared");
        case Shell.TransferOpening:
            //: The questions that a game asks before it installs are about to show.
            return qsTr("Opening");
        case Shell.TransferOpen:
            //: The questions that a game asks before it installs wait behind home.
            return qsTr("Paused");
        case Shell.TransferNeedsAnswer:
            return qsTr("This game asks questions before it installs");
        case Shell.TransferNotInstalled:
            return qsTr("Couldn't be installed");
        default:
            return share(transfer.copied, transfer.total);
        }
    }

    function timeLeft(seconds) {
        //: Time left; %1 is a length of time, such as "12 min".
        return qsTr("About %1").arg(duration(60 * Math.max(1, Math.round(seconds / 60))));
    }

    // `game` is the title of the game of the console that it was for; empty without one.
    function importFailure(reason, game) {
        switch (reason) {
        case Shell.DamagedFile:
            return qsTr("Damaged file");
        case Shell.NeedsNewerHearth:
            return qsTr("Needs a newer Hearth");
        case Shell.EncryptedGame:
            return qsTr("Encrypted game");
        case Shell.DoesNotGoWith:
            //: An update or an add-on that the installed game doesn't take: %1 is its title.
            return game !== "" ? qsTr("Doesn't go with %1").arg(game) : qsTr("Its game isn't on the console");
        case Shell.AfterAnother:
            //: An update that goes over another one, which failed.
            return qsTr("Goes after one that wasn't added");
        case Shell.GameOpen:
            //: What keeps an update from being added: %1 is the title of the game, which is open.
            return qsTr("Close %1 first").arg(game);
        case Shell.ForWhichGame:
            //: What to do with an update or an add-on whose game isn't known.
            return qsTr("Choose which game it's for");
        case Shell.NotInstalled:
            return qsTr("Couldn't be installed");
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

    // The product's own name, which some regions change; empty for a program made for
    // this console, which has none.
    function platform(system) {
        switch (system) {
        case Shell.GameBoyAdvance:
            return qsTr("Game Boy Advance");
        case Shell.FirstGameBoy:
            return qsTr("Game Boy");
        case Shell.GameBoyColor:
            return qsTr("Game Boy Color");
        case Shell.Nes:
            return qsTr("NES");
        case Shell.SuperNes:
            return qsTr("Super NES");
        case Shell.MegaDrive:
            return qsTr("Mega Drive");
        case Shell.FirstPlayStation:
            return qsTr("PlayStation");
        case Shell.NintendoDs:
            return qsTr("Nintendo DS");
        case Shell.Nintendo3ds:
            return qsTr("Nintendo 3DS");
        case Shell.PlayStationPortable:
            return qsTr("PlayStation Portable");
        case Shell.Pc:
            return qsTr("PC");
        default:
            return "";
        }
    }

    // Why an update stopped; empty for one that did not.
    function updateEnd(end) {
        switch (end) {
        case Shell.UpdateDriveRemoved:
            return qsTr("The USB drive was removed. This console is unchanged.");
        case Shell.UpdateNotDownloaded:
            return qsTr("The update couldn't be downloaded. This console is unchanged.");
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
            //: The screens in use: the external display alone.
            return qsTr("External");
        case Shell.ThisScreen:
            //: The screens in use: the console's own alone.
            return qsTr("This screen");
        case Shell.BothScreens:
            //: The screens in use: the external display and the console's own.
            return qsTr("Both");
        default:
            return "";
        }
    }

    function interfaceSize(size) {
        switch (size) {
        case Shell.LargeSize:
            //: A size of the interface, above Standard.
            return qsTr("Large");
        case Shell.LargerSize:
            //: The biggest size of the interface, above Large.
            return qsTr("Larger");
        default:
            //: The usual size of the interface, below Large.
            return qsTr("Standard");
        }
    }

    // The city and the offset of the time zone in use, on the Julian day
    // `day`: "Paris (UTC+01:00)", or "UTC" alone.
    function timeZone(shell, day) {
        if (shell.timeZone === "")
            return "";
        if (shell.timeZone === "UTC")
            return zoneRegion(Shell.UtcRegion);
        const city = shell.cityOf(shell.timeZone, day);
        if (city.name === undefined)
            return "";
        //: A time zone: %1 is a city and %2 its offset, "Paris (UTC+01:00)".
        return qsTr("%1 (%2)").arg(city.name).arg(offset(city.offset));
    }

    function hourCycle(twelveHour) {
        return twelveHour ? qsTr("12-hour") : qsTr("24-hour");
    }

    // What the buttons do on the date and the time, at rest and edited.
    function clockHints(editing) {
        return editing ? [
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
        ] : [
            {
                button: HintBar.Back,
                label: qsTr("Back")
            },
            {
                button: HintBar.Accept,
                //: Starts changing the date or the time.
                label: qsTr("Edit")
            }
        ];
    }

    // The offset of a time zone, in minutes from UTC: "UTC+01:00".
    function offset(minutes) {
        const twoDigits = number => String(number).padStart(2, "0");
        const size = Math.abs(minutes);
        return "UTC" + (minutes < 0 ? "\u2212" : "+") + twoDigits(Math.floor(size / 60)) + ":" + twoDigits(size % 60);
    }

    // Where the player looks for a time zone first.
    function zoneRegion(region) {
        switch (region) {
        case Shell.Africa:
            return qsTr("Africa");
        case Shell.America:
            return qsTr("America");
        case Shell.Antarctica:
            return qsTr("Antarctica");
        case Shell.Asia:
            return qsTr("Asia");
        case Shell.Atlantic:
            //: The islands of the Atlantic Ocean.
            return qsTr("Atlantic");
        case Shell.Australia:
            return qsTr("Australia");
        case Shell.Europe:
            return qsTr("Europe");
        case Shell.Indian:
            //: The islands of the Indian Ocean.
            return qsTr("Indian Ocean");
        case Shell.Pacific:
            //: The islands of the Pacific Ocean.
            return qsTr("Pacific");
        case Shell.UtcRegion:
            //: Coordinated Universal Time, the time zone of no place.
            return qsTr("UTC");
        default:
            return "";
        }
    }

    // Of a delay before the console acts by itself; 0 is never.
    function delay(minutes) {
        if (minutes === 0)
            return qsTr("Never");
        if (minutes < 60)
            //: A length of time under an hour, in minutes: "47 min".
            return qsTr("%1 min").arg(minutes);
        //: A length of time in hours: "2 h".
        return qsTr("%1 h").arg(minutes / 60);
    }

    function picture(picture) {
        switch (picture) {
        case Shell.SoftPicture:
            //: A look of the picture of games: smoothed.
            return qsTr("Soft");
        case Shell.OriginalPicture:
            //: A look of the picture of games: as on the screen of their time.
            return qsTr("Original screen");
        default:
            //: A look of the picture of games: every pixel crisp.
            return qsTr("Sharp");
        }
    }

    function surround(surround) {
        return surround === Shell.BlurredPicture ? qsTr("Blurred picture") : qsTr("Black bars");
    }

    readonly property string wifiBlocked: qsTr("Turned off by a switch on this device")
    readonly property string bluetoothOff: qsTr("Bluetooth is off in airplane mode")
    readonly property string bluetoothNeeded: qsTr("The controller you're using needs Bluetooth")
    readonly property string networkSetsClock: qsTr("The network sets the clock")
    readonly property string waitForDevice: qsTr("Wait for the other device")
    readonly property string airplaneMode: qsTr("Airplane mode")
    //: What a network being joined does, or a device being paired.
    readonly property string connecting: qsTr("Connecting…")
    //: What a button does to a setting that is on.
    readonly property string turnOff: qsTr("Turn off")
    //: What a button does to a setting that is off.
    readonly property string turnOn: qsTr("Turn on")

    readonly property string testButtons: qsTr("Test buttons")
    readonly property string changePlayerOrder: qsTr("Change player order")
    readonly property string pairController: qsTr("Pair a controller")
    readonly property string pairHeadphones: qsTr("Pair headphones")

    function controllerNumber(player) {
        //: %1 is the number of a player, from 1.
        return qsTr("Controller %L1").arg(player);
    }

    function percent(value) {
        //: %1 is a percentage.
        return qsTr("%L1 %").arg(value);
    }

    // What tells one of the shell's `unpairedControllers` from its like: its
    // name and its battery.
    function connectedController(controller) {
        const battery = controller.battery ?? -1;
        return [controller.name ?? "", battery >= 0 ? percent(battery) : ""].filter(part => part !== "").join(" · ");
    }

    //: Why the open game can't be removed, or its drive ejected: %1 is its
    //: title.
    readonly property string closeFirst: qsTr("Close %1 first")
    //: Why the buttons of a controller can't be tested: %1 is the title of
    //: the open game.
    readonly property string closeToTest: qsTr("Close %1 to test buttons")
    //: %1 is the title of a game.
    readonly property string gameClosing: qsTr("%1 is closing")

    // For one of the shell's `gamesDrives` or `disks`.
    function driveName(drive) {
        //: A disk that does not say its name.
        return drive?.name || qsTr("Unnamed drive");
    }

    // For one of the shell's `devices`, `headphones` or `foundDevices`.
    function deviceIcon(device) {
        switch (device.kind) {
        case Shell.KeyboardDevice:
            return "keyboard";
        case Shell.AudioDevice:
            return "headphones";
        default:
            return "game-controller";
        }
    }

    // What A does on a setting that is on or off.
    function switches(on) {
        return on ? turnOff : turnOn;
    }

    // `network` is the name of the network that the player joins.
    function entryTitle(subject, network) {
        switch (subject) {
        case Shell.PasswordText:
            return qsTr("Password");
        case Shell.NetworkPasswordText:
            //: %1 is the name of a Wi-Fi network.
            return qsTr("Password for %1").arg(network);
        case Shell.WrongPasswordText:
            //: %1 is the name of a Wi-Fi network.
            return qsTr("Wrong password for %1").arg(network);
        case Shell.NetworkNameText:
            return qsTr("Network name");
        default:
            //: The title of the screen where the player types a name.
            return qsTr("Name");
        }
    }

    // What a key of the on-screen keyboard without a label reads, empty for
    // one that shows an icon.
    function keyWord(kind, symbols) {
        switch (kind) {
        case TextEntryView.PageKey:
            //: On the key of the on-screen keyboard that shows the letters again.
            return symbols ? qsTr("abc") : "#+=";
        case TextEntryView.SpaceKey:
            //: On the space bar of the on-screen keyboard.
            return qsTr("Space");
        case TextEntryView.DoneKey:
            //: On the key of the on-screen keyboard that accepts the text.
            return qsTr("Done");
        case TextEntryView.EnterKey:
            //: On the key of the on-screen keyboard that does what Enter does in a program.
            return qsTr("Enter");
        default:
            return "";
        }
    }

    // The spoken name of a key that is not a character.
    function keyName(kind, label, shift, symbols, revealed) {
        switch (kind) {
        case TextEntryView.ArrangementKey:
            //: The spoken name of the key that changes where the letters of the on-screen keyboard stand. %1 is where they stand: "AZERTY".
            return qsTr("Keyboard layout: %1").arg(label);
        case TextEntryView.BackspaceKey:
            //: The spoken name of the key that erases the character before.
            return qsTr("Backspace");
        case TextEntryView.ShiftKey:
            if (shift === TextEntryView.ShiftLock)
                //: The spoken name of the Shift key while all letters are capitals.
                return qsTr("Shift, locked");
            if (shift === TextEntryView.ShiftOnce)
                //: The spoken name of the Shift key while the next letter is a capital.
                return qsTr("Shift, on");
            return qsTr("Shift");
        case TextEntryView.PageKey:
            //: The spoken names of the key that changes the page of the keyboard.
            return symbols ? qsTr("Letters") : qsTr("Symbols");
        case TextEntryView.LeftKey:
            //: The spoken name of the key that moves the caret in the text.
            return qsTr("Caret left");
        case TextEntryView.RightKey:
            //: The spoken name of the key that moves the caret in the text.
            return qsTr("Caret right");
        case TextEntryView.RevealKey:
            return revealed ? qsTr("Hide password") : qsTr("Show password");
        case TextEntryView.SideKey:
            //: The spoken name of the key that moves the on-screen keyboard to the other side of the screen: from the bottom to the top, and back.
            return qsTr("Move the keyboard");
        default:
            return keyWord(kind, symbols);
        }
    }

    // Why a text that is too short cannot be given back.
    function atLeast(count) {
        return qsTr("At least %Ln characters", "", count);
    }

    function confirmChoice(choice) {
        return choice === Shell.AlwaysBottom ? qsTr("Bottom button") : qsTr("Follow the controller");
    }

    function buttonLayout(layout) {
        return layout === Shell.MatchingLabels ? qsTr("Matching labels") : qsTr("Original layout");
    }

    // A button of a game's own console, as printed on it.
    function gameButton(mark) {
        switch (mark) {
        case Shell.MarkA:
            return "A";
        case Shell.MarkB:
            return "B";
        case Shell.MarkC:
            return "C";
        case Shell.MarkX:
            return "X";
        case Shell.MarkY:
            return "Y";
        case Shell.MarkZ:
            return "Z";
        case Shell.MarkL:
            return "L";
        case Shell.MarkR:
            return "R";
        case Shell.MarkL1:
            return "L1";
        case Shell.MarkR1:
            return "R1";
        case Shell.MarkL2:
            return "L2";
        case Shell.MarkR2:
            return "R2";
        case Shell.MarkL3:
            return "L3";
        case Shell.MarkR3:
            return "R3";
        case Shell.MarkMode:
            return "Mode";
        case Shell.MarkSelect:
            return "Select";
        case Shell.MarkStart:
            return "Start";
        case Shell.MarkCross:
            //: The button of a PlayStation controller marked with a cross.
            return qsTr("Cross");
        case Shell.MarkCircle:
            //: The button of a PlayStation controller marked with a circle.
            return qsTr("Circle");
        case Shell.MarkSquare:
            //: The button of a PlayStation controller marked with a square.
            return qsTr("Square");
        case Shell.MarkTriangle:
            //: The button of a PlayStation controller marked with a triangle.
            return qsTr("Triangle");
        default:
            return "";
        }
    }

    // What closing the open game or app loses; empty for an app whose data is
    // saved.
    function lostByClosing(saveError, name, app) {
        switch (saveError) {
        case Shell.StorageFull:
            if (app)
                //: %1 is the title of an app.
                return qsTr("%1 couldn't save its data because storage is full. Its latest changes will be lost.").arg(name);
            //: %1 is the title of a game.
            return qsTr("%1 couldn't save because storage is full. Progress since its last successful save will be lost.").arg(name);
        case Shell.OtherSaveError:
            if (app)
                //: %1 is the title of an app.
                return qsTr("%1 couldn't save its data. Its latest changes will be lost.").arg(name);
            //: %1 is the title of a game.
            return qsTr("%1 couldn't save. Progress since its last successful save will be lost.").arg(name);
        default:
            return app ? "" : qsTr("Progress since the game's last save will be lost.");
        }
    }

    // What closing the installation of a game that asks questions undoes.
    readonly property string lostInstallation: qsTr("The game won't be installed. Its questions can be answered again later.")

    // `name` is the game's title, the display's name, the battery's percentage
    // or a version; `count` and `others` are games, or `count` is a player
    // number.
    function notice(kind, name, app, count, others) {
        switch (kind) {
        case Shell.GamesToImport:
            return count > 0 ? qsTr("USB drive connected · %Ln games to import", "", count) : qsTr("USB drive connected · no new games");
        case Shell.ProgramFound:
            //: %1 is the title of a game or an app that the USB drive installs.
            return qsTr("USB drive connected · %1").arg(name);
        case Shell.ProgramsToInstall:
            //: %1 counts games and apps, such as "3 to install".
            return qsTr("USB drive connected · %1").arg(toInstall(count));
        case Shell.NoGamesFound:
            return qsTr("USB drive connected · no games found");
        case Shell.DriveUnreadable:
            return qsTr("This USB drive can't be read");
        case Shell.DriveRemoved:
            return qsTr("USB drive removed");
        case Shell.RemovedDuringImport:
            //: %L1 is how many of the %Ln games are on the console.
            return qsTr("USB drive removed · %L1 of %Ln games imported", "", others).arg(count);
        case Shell.ImportFinished:
            if (others === 0)
                return count > 0 ? qsTr("%Ln games imported", "", count) : qsTr("No games imported");
            if (count === 0)
                return qsTr("%Ln games not imported", "", others);
            //: %Ln games are on the console; %L1 others are not.
            return qsTr("%Ln games imported · %L1 not imported", "", count).arg(others);
        case Shell.GamesUpdated:
            if (others === 0)
                return qsTr("%Ln games updated", "", count);
            //: %Ln games of the console were updated; %L1 files were not imported.
            return qsTr("%Ln games updated · %L1 not imported", "", count).arg(others);
        case Shell.TransferAdded:
            //: %1 is the title of a game or an app that was downloaded: it is on the console.
            return qsTr("%1 was added").arg(name);
        case Shell.TransferNeedsPlayer:
            //: %1 is the title of a game or an app whose installation waits for the player.
            return qsTr("%1 needs you to continue").arg(name);
        case Shell.TransferFailed:
            //: %1 is the title of a game or an app.
            return qsTr("%1 couldn't be added").arg(name);
        case Shell.NotEnoughSpace:
            return qsTr("Not enough space for these games");
        case Shell.NothingSelected:
            return qsTr("Include a game to import it");
        case Shell.GameBeyondConsole:
            return qsTr("This console can't run this game");
        case Shell.RecipeBusy:
            return qsTr("The USB drive is being read");
        case Shell.RecipeUnreadable:
            return qsTr("The USB drive can't be read");
        case Shell.RecipeLacksDownload:
            //: %1 is the name of a file that must be on the USB drive.
            return qsTr("The USB drive lacks the file %1").arg(name);
        case Shell.RecipeLacksFile:
            //: %1 describes a file that the player owns, such as "Your copy of the game".
            return qsTr("A file is missing: %1").arg(name);
        case Shell.RecipeUnderWay:
            return qsTr("Already in the transfers");
        case Shell.RecipeInstalled:
            return qsTr("Already on the console");
        case Shell.RecipeOtherKind:
            //: An app cannot take the place of a game, nor a game that of an app.
            return qsTr("It can't replace what the console has under the same name");
        case Shell.RecipeOpen:
            return qsTr("Close it before you replace it");
        case Shell.NothingToSupply:
            return qsTr("There is no such file on the USB drive or the console");
        case Shell.BeingInstalled:
            //: %1 is the title of a game or an app.
            return qsTr("%1 is being updated").arg(name);
        case Shell.WaitForImport:
            return qsTr("Wait until the import finishes");
        case Shell.WaitForUpdate:
            return qsTr("Wait until the update finishes");
        case Shell.WaitForInstallation:
            return qsTr("Wait until the installation finishes");
        case Shell.ConnectToUpdate:
            return qsTr("Connect the charger to update");
        case Shell.ConnectToInstall:
            return qsTr("Connect the charger to install");
        case Shell.UpdateFound:
            //: %1 is the version of the system that the update brings.
            return qsTr("Version %1 is on the USB drive, ready to install from Settings\u00a0›\u00a0System").arg(name);
        case Shell.UpdateOnline:
            //: %1 is the version of the system that the update brings.
            return qsTr("Version %1 is available, ready to download from Settings\u00a0›\u00a0System").arg(name);
        case Shell.UpdateDamaged:
            return qsTr("The update on this USB drive is damaged");
        case Shell.UpdateReady:
            return qsTr("The system update is ready: restart to finish");
        case Shell.UpdateStopped:
            return qsTr("The system update stopped, and this console is unchanged");
        case Shell.Updated:
            //: %1 is the version of the system that the update brings.
            return qsTr("Updated to version %1").arg(name);
        case Shell.RolledBack:
            //: %1 is the version of the system that the update brings.
            return qsTr("The update to version %1 didn't start, so this console is back on the version before it").arg(name);
        case Shell.Crashed:
            if (app)
                return qsTr("%1 stopped unexpectedly").arg(name);
            //: %1 is the title of a game.
            return qsTr("%1 stopped unexpectedly, and your last save is safe").arg(name);
        case Shell.CrashedUnwatched:
            //: %1 is the title of a game or an app.
            return qsTr("%1 stopped unexpectedly").arg(name);
        case Shell.DisplayLost:
            if (app)
                //: %1 is the title of an app.
                return qsTr("%1 was closed when the display restarted").arg(name);
            //: %1 is the title of a game.
            return qsTr("%1 was closed when the display restarted, and its save was kept").arg(name);
        case Shell.SaveFailed:
            if (app)
                //: %1 is the title of an app.
                return qsTr("%1 was closed because its data couldn't be saved, perhaps because storage is full").arg(name);
            //: %1 is the title of a game.
            return qsTr("%1 was closed because its progress couldn't be saved, perhaps because storage is full").arg(name);
        case Shell.NotSavedStorageFull:
            if (app)
                //: %1 is the title of an app.
                return qsTr("Couldn't save the data of %1: storage is full, so keep the app open and free some space").arg(name);
            //: %1 is the title of a game.
            return qsTr("Couldn't save %1: storage is full, so keep the game open and free some space").arg(name);
        case Shell.NotSaved:
            if (app)
                //: %1 is the title of an app.
                return qsTr("%1 couldn't save its data").arg(name);
            //: %1 is the title of a game.
            return qsTr("%1 couldn't save").arg(name);
        case Shell.ClosedUnsaved:
            if (app)
                //: %1 is the title of an app.
                return qsTr("%1 closed without saving its latest data").arg(name);
            //: %1 is the title of a game.
            return qsTr("%1 closed without saving its latest progress").arg(name);
        case Shell.CrashedUnsaved:
            if (app)
                //: %1 is the title of an app.
                return qsTr("%1 stopped unexpectedly, and its latest data couldn't be saved").arg(name);
            //: %1 is the title of a game.
            return qsTr("%1 stopped unexpectedly, and its latest progress couldn't be saved").arg(name);
        case Shell.ContentUnreadable:
            //: %1 is the title of a game.
            return qsTr("%1 can't be read and may be damaged").arg(name);
        case Shell.DisplayFailed:
            //: %1 is the title of a game.
            return qsTr("%1 couldn't display its picture").arg(name);
        case Shell.StartFailed:
            //: %1 is the title of a game.
            return qsTr("%1 couldn't start").arg(name);
        case Shell.Unresponsive:
            //: %1 is the title of a game.
            return qsTr("%1 stopped responding and was closed").arg(name);
        case Shell.CloseFailed:
            //: %1 is the title of a game.
            return qsTr("%1 couldn't be closed").arg(name);
        case Shell.NotRemoved:
            //: %1 is the title of a game.
            return qsTr("%1 couldn't be removed").arg(name);
        case Shell.NotWentBack:
            //: %1 is the title of a game.
            return qsTr("%1 couldn't go back to its previous version").arg(name);
        case Shell.PreviousNotDeleted:
            //: %1 is the title of a game.
            return qsTr("The previous version of %1 couldn't be deleted").arg(name);
        case Shell.SaveNotDeleted:
            return qsTr("The save couldn't be deleted");
        case Shell.DriveRemovedInGame:
            //: %1 is the title of a game.
            return qsTr("%1 was closed because its drive was removed").arg(name);
        case Shell.ConnectDrive:
            if (name === "")
                return qsTr("Connect the drive this game is on to play it");
            //: %1 is the name of a drive, such as "Samsung T7".
            return qsTr("Connect the drive %1 to play this game").arg(name);
        case Shell.DriveReady:
            return qsTr("The drive is ready, and new games go to it");
        case Shell.DriveNotPrepared:
            return qsTr("The drive couldn't be prepared for games");
        case Shell.DriveEjected:
            return qsTr("The drive can be removed now");
        case Shell.DriveNotEjected:
            return qsTr("The drive couldn't be ejected");
        case Shell.DriveNotForgotten:
            return qsTr("The drive couldn't be forgotten");
        case Shell.GamesDriveUnreadable:
            return qsTr("The games on the drive can't be read");
        case Shell.WaitForDrive:
            return qsTr("Wait until the drive is ready");
        case Shell.DiscNotChanged:
            //: The player chose another disc of the open game, which could not be read.
            return qsTr("The disc couldn't be changed");
        case Shell.SleepFailed:
            return qsTr("The console couldn't go to sleep");
        case Shell.RestartFailed:
            return qsTr("The console couldn't restart");
        case Shell.PowerOffFailed:
            return qsTr("The console couldn't power off");
        case Shell.ResetFailed:
            return qsTr("The console couldn't be reset");
        case Shell.ClockFailed:
            return qsTr("The console couldn't set its clock");
        case Shell.LanguageFailed:
            return qsTr("The console couldn't change its language");
        case Shell.NowOnThisScreen:
            return qsTr("Now showing on this screen");
        case Shell.NowOnExternalScreen:
            return qsTr("Now showing on the external display");
        case Shell.NowOnDisplay:
            //: %1 is the name of a display, such as "Samsung S90".
            return qsTr("Now showing on %1").arg(name);
        case Shell.SoundOnSpeakers:
            return qsTr("Sound: console speakers");
        case Shell.SoundOnHeadphones:
            return qsTr("Sound: headphones");
        case Shell.SoundOnTv:
            return qsTr("Sound: TV");
        case Shell.SoundOnDevice:
            //: %1 is the name of the headphones, the speaker or the TV that
            //: the sound comes out of.
            return qsTr("Sound: %1").arg(name);
        case Shell.SwitchFailed:
            return qsTr("The console couldn't switch screens");
        case Shell.ProfileNotAdded:
            return qsTr("The profile couldn't be added");
        case Shell.ProfileNotChanged:
            return qsTr("The profile couldn't be changed");
        case Shell.ProfileNotRemoved:
            return qsTr("The profile couldn't be deleted");
        case Shell.BatteryLow:
            //: %1 is a percentage.
            return qsTr("Battery low: %1 %").arg(name);
        case Shell.BatteryAlmostEmpty:
            //: %1 is a percentage.
            return qsTr("Battery almost empty: %1 %").arg(name);
        case Shell.Charging:
            //: %1 is a percentage.
            return qsTr("Charging: %1 %").arg(name);
        case Shell.Charged:
            return qsTr("Battery charged");
        case Shell.ControllerConnected:
            //: %1 is the number of a player, from 1.
            return qsTr("Controller %L1 connected").arg(count);
        case Shell.ControllerDisconnected:
            //: %1 is the number of a player, from 1.
            return qsTr("Controller %L1 disconnected").arg(count);
        case Shell.NetworkSetsClock:
            return networkSetsClock;
        case Shell.NetworkNeedsAccount:
            return qsTr("The console can't join a network that needs a user account");
        case Shell.NetworkTooOld:
            return qsTr("The console can't join a network whose protection is too old");
        case Shell.WifiBlocked:
            return wifiBlocked;
        case Shell.BluetoothOff:
            return bluetoothOff;
        case Shell.BluetoothNeeded:
            return bluetoothNeeded;
        case Shell.DeviceConnecting:
            return connecting;
        case Shell.WaitForDevice:
            return waitForDevice;
        case Shell.DeviceNotForgotten:
            return qsTr("The device couldn't be forgotten");
        case Shell.CloseToTest:
            return closeToTest.arg(name);
        case Shell.CloseFirst:
            return closeFirst.arg(name);
        case Shell.GameClosing:
            return gameClosing.arg(name);
        case Shell.TestFailed:
            return qsTr("The controller's buttons can't be tested right now");
        default:
            return "";
        }
    }
}
