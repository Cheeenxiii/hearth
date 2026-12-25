pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The Settings screen: the sections as tabs, over the rows of the open one or
// the page that one of them opened. What has the focus shows beside them, or
// under them on a narrow screen.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Of the title of the screen, which the tabs follow.
    required property real titleWidth
    // Whether the focused row is drawn focused.
    required property bool showsFocus
    // Whether the screen has the focus, and its edges answer.
    property bool active: false

    // The lists of the time zones open over the row that asked for them.
    readonly property bool inZones: shell.zoneRegion >= 0
    // Over the rows of a section, one of which has the focus if any takes it.
    readonly property bool inSection: [Shell.AtNoRow, Shell.AtRows].includes(shell.settingsPlace) && !inZones
    readonly property bool inRows: shell.settingsPlace === Shell.AtRows && !inZones
    readonly property bool inThemes: shell.settingsPlace === Shell.AtTheme
    readonly property bool inLanguages: shell.settingsPlace === Shell.AtLanguage
    readonly property bool inClock: shell.settingsPlace === Shell.AtDateAndTime
    readonly property bool inNetwork: shell.settingsPlace === Shell.AtNetwork
    readonly property bool inStorageGames: shell.settingsPlace === Shell.AtStorageGames
    readonly property bool inKeptSaves: shell.settingsPlace === Shell.AtKeptSaves
    readonly property bool inController: shell.settingsPlace === Shell.AtController
    readonly property bool inControllerTest: shell.settingsPlace === Shell.AtControllerTest
    readonly property int firstController: shell.settingsRows.indexOf(Shell.ControllerRow)
    // The place of the first row of the list of networks, with "Other
    // network" at its end.
    readonly property int firstNetwork: shell.settingsRows.findIndex(row => row === Shell.NetworkRow || row === Shell.OtherNetworkRow)
    // The network of the focused row, or of the page open from it.
    readonly property var network: networkAt(shell.settingsFocus)
    readonly property int firstDevice: shell.settingsRows.indexOf(Shell.DeviceRow)
    // The place of the first headphones in the rows; -1 for none.
    readonly property int firstHeadphones: shell.settingsRows.indexOf(Shell.HeadphonesRow)
    // The paired device of the focused row, or of the page open from it.
    readonly property var device: deviceAt(shell.settingsFocus)
    readonly property int focusedRow: inRows && shell.settingsFocus >= 0 ? shell.settingsRows[shell.settingsFocus] : -1
    readonly property real contentBottom: height - metrics.descriptionBottom
    // L and R are buttons to try in the test of a controller.
    readonly property bool tabsShow: !inControllerTest
    // Whether the title of the screen shows: it gives way to the tabs when the
    // longest of their names leaves it too little room.
    readonly property bool titleShows: !tabsShow || !metrics.narrow && metrics.marginX + titleWidth + metrics.space5 + tabs.widest <= width - metrics.marginX
    readonly property real contentX: metrics.marginX - metrics.rowPadding
    // Whether what has the focus shows beside the rows.
    readonly property bool previewShows: tabsShow && !metrics.narrow
    readonly property real rowsWidth: previewShows ? Math.round(width * metrics.listShare) - contentX : width - 2 * contentX
    readonly property real rowsTop: metrics.narrow ? metrics.contentTop : metrics.settingsTop
    readonly property real rowsBottom: explanation.visible ? explanation.y - metrics.space4 : contentBottom
    readonly property bool storageKnown: shell.storageTotal > 0
    // The game that stands for all in the settings of their picture: the last one
    // played that has a cover, or -1.
    readonly property int pictureGame: shell.recentGames.find(game => !shell.titleIsApp(game) && shell.titleCover(game).toString() !== "") ?? -1
    readonly property int storedGameFocus: inStorageGames ? shell.storageGames[shell.settingsPageFocus] ?? -1 : -1
    // The name of what has the focus.
    readonly property string focusName: {
        if (inZones) {
            const city = shell.zoneCities[shell.zoneCity];
            return city ? city.name : Strings.zoneRegion(shell.zoneRegions[shell.zoneRegion] ?? -1);
        }
        if (inRows)
            return label(focusedRow, network, device, controllerAt(shell.settingsFocus));
        if (inThemes)
            return Strings.theme(shell.themes[shell.settingsPageFocus] ?? "");
        if (inLanguages)
            return shell.languages[shell.settingsPageFocus] ?? "";
        if (inClock)
            return qsTr("Date and time");
        if (inNetwork)
            return networkPage.focusName;
        if (inController)
            return controllerPage.focusName;
        if (inStorageGames)
            return shell.titleName(storedGameFocus);
        if (inKeptSaves)
            return keptSave(shell.keptSaves[shell.settingsPageFocus]).text;
        return "";
    }
    // What it says of itself.
    readonly property string focusText: {
        if (inRows)
            return description(focusedRow);
        if (inClock)
            return shell.networkSetsClock ? Strings.networkSetsClock : "";
        if (inNetwork)
            return networkPage.focusText;
        if (inStorageGames)
            return qsTr("Games, largest first. Choose one to remove it.");
        return "";
    }
    readonly property Component focusPicture: {
        if (inZones || inClock)
            return clockPicture;
        if (inThemes)
            return themePicture;
        if (inStorageGames)
            return coverPicture;
        if (inController)
            return focusIcon === "game-controller" ? controllerPicture : iconPicture;
        if (inNetwork)
            return iconPicture;
        if (shell.settingsPlace === Shell.AtAbout)
            return wordmarkPicture;
        switch (focusedRow) {
        case Shell.ThemeRow:
            return themePicture;
        case Shell.PictureRow:
        case Shell.SurroundRow:
        case Shell.FillScreenRow:
            return pictureGame >= 0 ? gamePicture : null;
        case Shell.ConfirmButtonRow:
        case Shell.ButtonsInGamesRow:
        case Shell.VibrationRow:
            return controllerPicture;
        case Shell.KeyboardLayoutRow:
            return keyboardPicture;
        case Shell.ZoneRow:
        case Shell.DateAndTimeRow:
        case Shell.HourCycleRow:
            return clockPicture;
        case Shell.DisplayModeRow:
        case Shell.ControllerRow:
        case Shell.DeviceRow:
        case Shell.HeadphonesRow:
        case Shell.NetworkRow:
            return iconPicture;
        default:
            return shell.settingsSection === Shell.StorageSection && inSection && storageKnown ? storagePicture : null;
        }
    }
    // The icon that shows what has the focus, where that is its picture.
    readonly property string focusIcon: {
        if (network)
            return signalIcon(network);
        if (device)
            return Strings.deviceIcon(device);
        return "game-controller";
    }
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        if (inControllerTest)
            return [
                {
                    button: HintBar.Home,
                    //: What a button does when it is held: it opens the menu.
                    label: qsTr("Hold for menu")
                },
                back
            ];
        if (inClock)
            return Strings.clockHints(shell.editedField !== Shell.NoField);
        if (inSection && focusedRow < 0)
            return [back];
        if (inZones || inThemes || inLanguages || inNetwork || inController || inStorageGames || inKeptSaves || opensPage(focusedRow) || focusedRow === Shell.NetworkRow || focusedRow === Shell.OtherNetworkRow)
            return [back,
                {
                    button: HintBar.Accept,
                    label: qsTr("Choose")
                }
            ];
        if (toggles(focusedRow))
            return [back,
                {
                    button: HintBar.Accept,
                    label: Strings.switches(isOn(focusedRow))
                }
            ];
        if (value(focusedRow, network, device, null) !== "")
            return [back,
                {
                    button: HintBar.LeftRight,
                    //: What left and right do on a setting: they go through its choices.
                    label: qsTr("Adjust")
                }
            ];
        return [back];
    }

    // The network of the row at `index`; null for another row.
    function networkAt(index) {
        return shell.settingsRows[index] === Shell.NetworkRow ? shell.networks[index - firstNetwork] ?? null : null;
    }

    // The device of the row at `index`; null for another row.
    function deviceAt(index) {
        switch (shell.settingsRows[index]) {
        case Shell.DeviceRow:
            return shell.devices[index - firstDevice] ?? null;
        case Shell.HeadphonesRow:
            return shell.headphones[index - firstHeadphones] ?? null;
        default:
            return null;
        }
    }

    // The controller of the row at `index`; null for another row.
    function controllerAt(index) {
        return shell.settingsRows[index] === Shell.ControllerRow ? shell.unpairedControllers[index - firstController] ?? null : null;
    }

    function signalIcon(network) {
        return ["wifi-none", "wifi-low", "wifi-medium", "wifi-high"][network.signal];
    }

    function standing(network) {
        switch (network.standing) {
        case Shell.KnownNetwork:
            //: A Wi-Fi network that the console joined before.
            return qsTr("Known");
        case Shell.NetworkOutOfRange:
            return qsTr("Out of range");
        case Shell.ConnectingNetwork:
            return Strings.connecting;
        case Shell.ConnectedNetwork:
            return qsTr("Connected");
        case Shell.AccountNetwork:
            //: Why the console cannot join a Wi-Fi network.
            return qsTr("Needs a user account");
        case Shell.OutdatedNetwork:
            //: Why the console cannot join a Wi-Fi network.
            return qsTr("Protection too old");
        default:
            return "";
        }
    }

    // Whether what A does on the row is not possible.
    function isGreyed(row, network) {
        if (row === Shell.WifiRow)
            return shell.wifiBlocked;
        if (row === Shell.PairControllerRow || row === Shell.PairHeadphonesRow)
            return !shell.bluetoothOn;
        if (row === Shell.BluetoothRow)
            return shell.bluetoothNeeded;
        return row === Shell.NetworkRow && [Shell.AccountNetwork, Shell.OutdatedNetwork].includes(network?.standing);
    }

    function sectionIcon(section) {
        switch (section) {
        case Shell.DisplaySection:
            return "monitor";
        case Shell.SoundSection:
            return "speaker-high";
        case Shell.ControllersSection:
            return "game-controller";
        case Shell.NetworkSection:
            return "network";
        case Shell.StorageSection:
            return "hard-drive";
        case Shell.RegionSection:
            return "globe";
        default:
            return "gear-six";
        }
    }

    function sectionLabel(section) {
        switch (section) {
        case Shell.DisplaySection:
            //: The section of the settings of the picture and the screens.
            return qsTr("Display");
        case Shell.SoundSection:
            return qsTr("Sound");
        case Shell.ControllersSection:
            return qsTr("Controllers");
        case Shell.NetworkSection:
            return qsTr("Network");
        case Shell.StorageSection:
            //: The section of the settings about the room left on the console.
            return qsTr("Storage");
        case Shell.RegionSection:
            return qsTr("Language and region");
        default:
            return qsTr("System");
        }
    }

    function label(row, network, device, controller) {
        switch (row) {
        case Shell.ControllerRow:
            return Strings.controllerNumber(controller?.player ?? 0);
        case Shell.PlayerOrderRow:
            return Strings.changePlayerOrder;
        case Shell.PairControllerRow:
            return Strings.pairController;
        case Shell.PairHeadphonesRow:
            return Strings.pairHeadphones;
        case Shell.DeviceRow:
        case Shell.HeadphonesRow:
            return device?.name ?? "";
        case Shell.AirplaneModeRow:
            return Strings.airplaneMode;
        case Shell.BluetoothRow:
            return qsTr("Bluetooth");
        case Shell.WiredRow:
            return qsTr("Wired connection");
        case Shell.WifiRow:
            return qsTr("Wi-Fi");
        case Shell.NetworkRow:
            return network?.name ?? "";
        case Shell.OtherNetworkRow:
            return qsTr("Other network");
        case Shell.StorageGamesRow:
            return qsTr("Games on the console");
        case Shell.SavesRow:
            //: The saves of the games, in a list of what fills the storage.
            return qsTr("Saves");
        case Shell.KeptSavesRow:
            //: The saves of the games that were removed from the console.
            return qsTr("Saves without a game");
        case Shell.SystemDataRow:
            return qsTr("System and other data");
        case Shell.FreeSpaceRow:
            return qsTr("Free space");
        case Shell.ThemeRow:
            //: What a player has behind home.
            return qsTr("Theme");
        case Shell.InterfaceSizeRow:
            return qsTr("Interface size");
        case Shell.ScreenOffRow:
            return qsTr("Screen off after");
        case Shell.SleepAfterRow:
            //: "This screen" is the console's own.
            return qsTr("Sleep after on this screen");
        case Shell.SleepAfterOnTvRow:
            return shell.settingsRows.includes(Shell.SleepAfterRow) ? qsTr("Sleep after on a TV") : qsTr("Sleep after");
        case Shell.PictureRow:
            //: The look of the picture of games.
            return qsTr("Picture");
        case Shell.SurroundRow:
            return qsTr("Around the picture");
        case Shell.FillScreenRow:
            return qsTr("Fill the screen");
        case Shell.DisplayModeRow:
            //: Which screens are on.
            return qsTr("Screen");
        case Shell.ConfirmButtonRow:
            //: The button that chooses in menus.
            return qsTr("Confirm button");
        case Shell.ButtonsInGamesRow:
            return qsTr("Buttons in games");
        case Shell.VolumeSettingRow:
            return qsTr("Volume");
        case Shell.InterfaceSoundsRow:
            return qsTr("Interface sounds");
        case Shell.VibrationRow:
            return qsTr("Vibration");
        case Shell.LanguageRow:
            return qsTr("Language");
        case Shell.KeyboardLayoutRow:
            return qsTr("Keyboard layout");
        case Shell.ZoneRow:
            return qsTr("Time zone");
        case Shell.DateAndTimeRow:
            return qsTr("Date and time");
        case Shell.HourCycleRow:
            return qsTr("Time format");
        case Shell.ReducedMotionRow:
            return qsTr("Reduced motion");
        case Shell.SystemUpdateRow:
            return qsTr("System update");
        case Shell.LookForUpdatesRow:
            return qsTr("Look for updates");
        case Shell.AboutRow:
            return qsTr("About");
        case Shell.FactoryResetRow:
            return qsTr("Factory reset");
        default:
            return "";
        }
    }

    function description(row) {
        switch (row) {
        case Shell.ControllerRow:
            return qsTr("Test its buttons.");
        case Shell.PlayerOrderRow:
            return qsTr("Choose which controller is player 1, 2 and so on.");
        case Shell.PairControllerRow:
            return qsTr("Connects a wireless controller or keyboard by Bluetooth.");
        case Shell.PairHeadphonesRow:
            return qsTr("Connects wireless headphones or a speaker by Bluetooth.");
        case Shell.AirplaneModeRow:
            if (shell.airplaneMode && shell.bluetoothOn)
                return qsTr("Bluetooth stays on for your controller.");
            return qsTr("Turns off Wi-Fi, and Bluetooth unless your controller needs it.");
        case Shell.BluetoothRow:
            return qsTr("Wireless controllers and headphones use Bluetooth.");
        case Shell.WiredRow:
            return shell.wiredConnected ? qsTr("Connected by cable.") : qsTr("Connects when a network cable is plugged in.");
        case Shell.WifiRow:
            return qsTr("The console works without a network.");
        case Shell.OtherNetworkRow:
            return qsTr("Joins a network that doesn't show its name.");
        case Shell.DateAndTimeRow:
            return qsTr("Set here by hand, or by the network while the console is connected.");
        case Shell.ThemeRow:
            return qsTr("What is behind home. Each profile has its own.");
        case Shell.InterfaceSizeRow:
            return qsTr("Makes text and controls larger on all screens.");
        case Shell.ScreenOffRow:
            return qsTr("The screen dims, then turns off when the console isn't used. Any button wakes it.");
        case Shell.SleepAfterRow:
        case Shell.SleepAfterOnTvRow:
            return qsTr("The console goes to sleep when it isn't used. A paused game stays paused.");
        case Shell.PictureRow:
            //: The choices of the picture are named as in their own strings:
            //: Sharp, Soft and Original screen.
            return qsTr("Sharp keeps every pixel crisp. Soft smooths the picture. Original screen shows each game as it looked on its console's own screen.");
        case Shell.SurroundRow:
            return qsTr("What fills the screen around the picture when its shape differs from the screen's.");
        case Shell.FillScreenRow:
            return qsTr("Stretches the picture to the whole screen.");
        case Shell.DisplayModeRow:
            return qsTr("Chooses which screens are on while an external display is connected.");
        case Shell.ConfirmButtonRow:
            return qsTr("A Nintendo controller confirms with A, on the right. Bottom button confirms at the same place on every controller.");
        case Shell.ButtonsInGamesRow:
            return qsTr("Original layout keeps each button where the game's own controller had it. Matching labels puts A on the button marked A, when your controller has one.");
        case Shell.InterfaceSoundsRow:
            return qsTr("Sounds when you move and choose in menus. Games are not affected.");
        case Shell.VibrationRow:
            return qsTr("Lets games make controllers vibrate.");
        case Shell.KeyboardLayoutRow:
            return qsTr("Where the letters are on the on-screen keyboard.");
        case Shell.ReducedMotionRow:
            return qsTr("Replaces movement with short fades.");
        case Shell.SystemUpdateRow:
            return qsTr("Update online or from a USB drive.");
        case Shell.LookForUpdatesRow:
            return qsTr("Tells you when an update is online. Nothing is downloaded until you choose to.");
        case Shell.FactoryResetRow:
            return qsTr("Erases games, profiles, saves and settings.");
        default:
            return "";
        }
    }

    // The row of a game in the list of those that fill the storage.
    function storedGame(game) {
        const blocked = game === shell.blocker;
        const reason = shell.blockerCloses ? Strings.gameClosing : Strings.closeFirst;
        return {
            text: shell.titleName(game),
            detail: blocked ? reason.arg(shell.titleName(game)) : "",
            value: Strings.size(shell.titleSize(game)),
            held: blocked
        };
    }

    // The row of a save without a game: whose it is shows with several
    // profiles.
    function keptSave(save) {
        const row = {
            //: A save whose game is not on the console, and whose title is lost.
            text: save.title || qsTr("Unknown game"),
            value: Strings.size(save.size)
        };
        if (shell.profiles.length > 1) {
            row.avatar = shell.avatarSource(save.profile.avatar);
            row.detail = Strings.profileName(save.profile);
        }
        return row;
    }

    // The header over the first row of a group.
    function header(row) {
        switch (row) {
        case Shell.PictureRow:
            return qsTr("Game picture");
        case Shell.SystemUpdateRow:
            //: The header of what concerns the system itself.
            return qsTr("Software");
        default:
            return "";
        }
    }

    function value(row, network, device, controller) {
        switch (row) {
        case Shell.ControllerRow:
            return controller ? Strings.connectedController(controller) : "";
        case Shell.DeviceRow:
        case Shell.HeadphonesRow:
            if (!device)
                return "";
            if (device.player > 0)
                return Strings.controllerNumber(device.player);
            return device.connected ? qsTr("Connected") : qsTr("Not connected");
        case Shell.PairControllerRow:
        case Shell.PairHeadphonesRow:
            return shell.bluetoothOn ? "" : Strings.bluetoothOff;
        case Shell.BluetoothRow:
            return shell.bluetoothNeeded ? Strings.bluetoothNeeded : "";
        case Shell.WifiRow:
            return shell.wifiBlocked ? Strings.wifiBlocked : "";
        case Shell.NetworkRow:
            return network ? standing(network) : "";
        case Shell.StorageGamesRow:
            if (shell.storageGames.length === 0)
                return Strings.gameCount(0);
            //: %1 is the size of the games, such as "42 GB".
            return qsTr("%1 · %Ln games", "", shell.storageGames.length).arg(Strings.size(shell.storageGamesSize));
        case Shell.KeptSavesRow:
            //: %1 is the size of the saves, such as "36 MB".
            return qsTr("%Ln saves · %1", "", shell.keptSaves.length).arg(Strings.size(shell.keptSaves.reduce((sum, save) => sum + save.size, 0)));
        case Shell.SavesRow:
            return measured(shell.storageSaves);
        case Shell.SystemDataRow:
            return measured(shell.storageOther);
        case Shell.FreeSpaceRow:
            return measured(shell.storageFree);
        case Shell.ThemeRow:
            return Strings.theme(shell.themes[shell.themeIndex] ?? "");
        case Shell.InterfaceSizeRow:
            return Strings.interfaceSize(shell.interfaceSize);
        case Shell.ScreenOffRow:
            return Strings.delay(shell.screenOffMinutes);
        case Shell.SleepAfterRow:
            return Strings.delay(shell.sleepMinutes);
        case Shell.SleepAfterOnTvRow:
            return Strings.delay(shell.sleepOnTvMinutes);
        case Shell.PictureRow:
            return Strings.picture(shell.picture);
        case Shell.SurroundRow:
            return Strings.surround(shell.surround);
        case Shell.DisplayModeRow:
            return Strings.displayMode(shell.screenChoice);
        case Shell.VolumeSettingRow:
            return Strings.level(shell.volume, shell.muted);
        case Shell.ConfirmButtonRow:
            return Strings.confirmChoice(shell.confirmChoice);
        case Shell.ButtonsInGamesRow:
            return Strings.buttonLayout(shell.buttonsInGames);
        case Shell.LanguageRow:
            return shell.languages[shell.languageIndex] ?? "";
        case Shell.KeyboardLayoutRow:
            return shell.keyboardLayout;
        case Shell.ZoneRow:
            return Strings.timeZone(shell, WallClock.today);
        case Shell.HourCycleRow:
            return Strings.hourCycle(shell.twelveHour);
        default:
            return "";
        }
    }

    // A size of the storage, negative until it is measured.
    function measured(bytes) {
        return bytes < 0 ? qsTr("Calculating…") : Strings.size(bytes);
    }

    // The rows that only tell something.
    function isReadOnly(row) {
        return [Shell.SavesRow, Shell.SystemDataRow, Shell.FreeSpaceRow].includes(row) || row === Shell.StorageGamesRow && shell.storageGames.length === 0;
    }

    function toggles(row) {
        return [Shell.FillScreenRow, Shell.InterfaceSoundsRow, Shell.VibrationRow, Shell.AirplaneModeRow, Shell.BluetoothRow,
            Shell.WiredRow, Shell.WifiRow, Shell.ReducedMotionRow, Shell.LookForUpdatesRow].includes(row);
    }

    function isOn(row) {
        switch (row) {
        case Shell.FillScreenRow:
            return shell.fillScreen;
        case Shell.InterfaceSoundsRow:
            return shell.interfaceSounds;
        case Shell.VibrationRow:
            return shell.vibration;
        case Shell.AirplaneModeRow:
            return shell.airplaneMode;
        case Shell.BluetoothRow:
            return shell.bluetoothOn;
        case Shell.WiredRow:
            return shell.wiredOn;
        case Shell.WifiRow:
            return shell.wifiOn;
        case Shell.ReducedMotionRow:
            return shell.reducedMotion;
        case Shell.LookForUpdatesRow:
            return shell.lookForUpdates;
        default:
            return false;
        }
    }

    function opensPage(row) {
        if (row === Shell.StorageGamesRow)
            return shell.storageGames.length > 0;
        return [Shell.PairHeadphonesRow, Shell.HeadphonesRow, Shell.KeptSavesRow, Shell.ControllerRow, Shell.PlayerOrderRow, Shell.PairControllerRow, Shell.DeviceRow,
            Shell.ThemeRow, Shell.LanguageRow, Shell.ZoneRow, Shell.DateAndTimeRow, Shell.SystemUpdateRow, Shell.AboutRow, Shell.FactoryResetRow].includes(row);
    }

    Component {
        id: themePicture

        ThemePreview {
            shell: root.shell
            metrics: root.metrics
            theme: root.inThemes ? root.shell.settingsPageFocus : root.shell.themeIndex
        }
    }

    Component {
        id: gamePicture

        PicturePreview {
            shell: root.shell
            metrics: root.metrics
            cover: root.shell.titleCover(root.pictureGame)
        }
    }

    Component {
        id: coverPicture

        Item {
            implicitHeight: root.metrics.previewHeight

            GamePicture {
                width: parent.height
                shell: root.shell
                metrics: root.metrics
                game: root.storedGameFocus
            }
        }
    }

    Component {
        id: controllerPicture

        Item {
            readonly property var drawing: root.shell.controllerDrawing

            implicitHeight: Math.min(root.metrics.previewHeight, width * drawing.height / drawing.width)

            ControllerDrawing {
                anchors.horizontalCenter: parent.horizontalCenter
                width: parent.height * parent.drawing.width / parent.drawing.height
                drawing: parent.drawing
                litButton: root.focusedRow === Shell.ConfirmButtonRow ? root.shell.confirmsRight ? Controller.RightButton : Controller.BottomButton : -1
                showsSigns: root.shell.buttonLabels !== Controller.Position
            }
        }
    }

    Component {
        id: keyboardPicture

        KeyboardPreview {
            metrics: root.metrics
            letters: root.shell.keyboardLetters
        }
    }

    Component {
        id: clockPicture

        Clock {
            metrics: root.metrics
            font.pixelSize: root.metrics.companionClockSize
        }
    }

    Component {
        id: storagePicture

        StorageUsage {
            shell: root.shell
            metrics: root.metrics
        }
    }

    Component {
        id: wordmarkPicture

        Wordmark {
            metrics: root.metrics
        }
    }

    Component {
        id: iconPicture

        Item {
            implicitHeight: root.metrics.previewIcon

            DisplayModeIcon {
                metrics: root.metrics
                size: root.metrics.previewIcon
                mode: root.focusedRow === Shell.DisplayModeRow ? root.shell.screenChoice : Shell.NoChoice
            }

            Icon {
                visible: root.focusedRow !== Shell.DisplayModeRow
                size: root.metrics.previewIcon
                name: root.focusIcon
                color: Tokens.textPrimary
            }
        }
    }

    Tabs {
        id: tabs

        visible: root.tabsShow
        x: root.metrics.marginX + (!root.metrics.narrow && root.titleShows ? root.titleWidth + root.metrics.space5 : 0)
        y: root.metrics.narrow ? root.metrics.tabBarTop : root.metrics.marginTop + (root.metrics.statusBarHeight - height) / 2
        width: parent.width - root.metrics.marginX - x
        shell: root.shell
        metrics: root.metrics
        labels: root.shell.settingsSections.map(root.sectionLabel)
        icons: root.shell.settingsSections.map(root.sectionIcon)
        current: root.shell.settingsSections.indexOf(root.shell.settingsSection)
    }

    SettingsPreview {
        x: root.contentX + root.rowsWidth + root.metrics.space6
        y: root.metrics.settingsTop
        width: parent.width - root.metrics.marginX - x
        height: root.contentBottom - y
        visible: root.previewShows
        metrics: root.metrics
        name: root.focusName
        text: root.focusText
        picture: root.focusPicture
    }

    Pages {
        anchors.fill: parent
        page: {
            if (root.shell.zoneRegion >= 0)
                return root.shell.zoneCity < 0 ? "regions" : "cities";
            return root.inSection ? "rows" : `place ${root.shell.settingsPlace}`;
        }

        Item {
            id: content

            x: root.contentX
            width: root.rowsWidth
            height: parent.height
            transform: Nudge {
                id: contentNudge

                metrics: root.metrics
            }

            Item {
                anchors.fill: parent
                visible: root.inSection

                RowList {
                    id: rows

                    // A header's own height, and the space under it.
                    readonly property real headerRoom: root.metrics.captionLine + root.metrics.space2

                    anchors.left: parent.left
                    anchors.right: parent.right
                    y: root.rowsTop
                    height: root.rowsBottom - (usage.visible ? usage.height + root.metrics.space4 : 0) - y
                    metrics: root.metrics
                    focusIndex: root.shell.settingsFocus

                    Repeater {
                        model: root.shell.settingsRows

                        delegate: MenuRow {
                            id: row

                            required property int index
                            required property int modelData
                            readonly property string header: {
                                if (index === root.firstNetwork)
                                    return qsTr("Networks");
                                if (index === root.firstController)
                                    //: The header of the controllers connected to the console.
                                    return qsTr("Connected", "controllers");
                                if (root.firstController >= 0 && modelData === Shell.ConfirmButtonRow)
                                    //: The header of what applies to every controller.
                                    return qsTr("All controllers");
                                if (index === root.firstDevice)
                                    //: The header of the controllers and keyboards paired.
                                    return qsTr("Paired devices");
                                if (index === root.firstHeadphones)
                                    //: The header of the headphones and speakers paired.
                                    return qsTr("Headphones");
                                return root.header(modelData);
                            }
                            readonly property bool headed: header !== ""
                            readonly property var network: root.networkAt(index)
                            readonly property var device: root.deviceAt(index)
                            readonly property var controller: root.controllerAt(index)
                            // Whether the search stands in the place of the networks.
                            readonly property bool searches: index === root.firstNetwork && root.shell.networkSearch !== Shell.NoSearch

                            gapAbove: index > 0 && headed ? root.metrics.space4 : 0
                            headerHeight: (index === 0 && !root.metrics.narrow || headed ? rows.headerRoom : 0) + (searches ? root.metrics.rowHeight : 0)
                            y: rows.places[index]?.top ?? 0
                            width: rows.width
                            metrics: root.metrics
                            icon: {
                                if (device)
                                    return Strings.deviceIcon(device);
                                return network ? root.signalIcon(network) : "";
                            }
                            text: root.label(modelData, network, device, controller)
                            textElide: Text.ElideRight
                            value: root.value(modelData, network, device, controller)
                            cycles: value !== "" && !toggles && !opensPage && !network && !root.isReadOnly(modelData)
                            aligned: network !== null
                            mark: network?.secured ? "lock-simple" : ""
                            held: root.isGreyed(modelData, network)
                            toggles: root.toggles(modelData)
                            on: root.isOn(modelData)
                            opensPage: network ? network.known && !held : root.opensPage(modelData)
                            focused: root.inRows && index === root.shell.settingsFocus && root.showsFocus

                            UiText {
                                x: root.metrics.rowPadding
                                y: -row.headerHeight
                                metrics: root.metrics
                                textStyle: UiText.Caption
                                color: Tokens.textTertiary
                                text: row.header
                            }

                            Row {
                                visible: row.searches
                                x: root.metrics.rowPadding
                                y: -height
                                height: root.metrics.rowHeight
                                spacing: root.metrics.iconGap

                                Spinner {
                                    visible: row.searches && root.shell.networkSearch === Shell.SearchingNetworks
                                    anchors.verticalCenter: parent.verticalCenter
                                    metrics: root.metrics
                                    size: root.metrics.iconRow
                                    color: Tokens.textTertiary
                                }

                                UiText {
                                    anchors.verticalCenter: parent.verticalCenter
                                    metrics: root.metrics
                                    color: Tokens.textTertiary
                                    text: root.shell.networkSearch === Shell.SearchingNetworks ? qsTr("Searching…") : qsTr("No Wi-Fi network in range.")
                                }
                            }
                        }
                    }
                }

                Rectangle {
                    visible: root.metrics.narrow
                    y: rows.y + rows.height - height
                    width: parent.width
                    height: root.metrics.hintFade
                    opacity: Math.max(0, Math.min(1, (rows.contentHeight - rows.contentY - rows.height) / height))
                    gradient: Gradient {
                        GradientStop {
                            position: 0
                            color: Qt.alpha(Tokens.bgBase, 0)
                        }
                        GradientStop {
                            position: 1
                            color: Tokens.bgBase
                        }
                    }
                }

                StorageUsage {
                    id: usage

                    x: root.metrics.rowPadding
                    y: rows.y + Math.min(rows.height, rows.contentHeight) + root.metrics.space4
                    width: parent.width - 2 * x
                    shell: root.shell
                    metrics: root.metrics
                    visible: root.metrics.narrow && root.shell.settingsSection === Shell.StorageSection && root.storageKnown
                }
            }

            Loader {
                y: root.rowsTop
                width: parent.width
                height: root.rowsBottom - y
                // Only the screen that shows builds the lists.
                active: root.visible

                sourceComponent: TimeZonePages {
                    shell: root.shell
                    metrics: root.metrics
                    showsFocus: root.showsFocus
                }
            }

            NetworkPage {
                id: networkPage

                y: root.rowsTop
                width: parent.width
                height: root.rowsBottom - y
                metrics: root.metrics
                network: root.network
                focusIndex: root.inNetwork ? root.shell.settingsPageFocus : -1
                showsFocus: root.showsFocus
                visible: root.inNetwork
            }

            ControllerPage {
                id: controllerPage

                y: root.rowsTop
                width: parent.width
                metrics: root.metrics
                title: root.device?.name ?? Strings.controllerNumber(root.shell.focusedController.player ?? 0)
                rows: root.shell.controllerPageRows
                focusedRow: root.inController ? root.shell.settingsPageFocus : -1
                showsFocus: root.showsFocus
                testBlocker: {
                    if (root.shell.blocker < 0)
                        return "";
                    const reason = root.shell.blockerCloses ? Strings.gameClosing : Strings.closeToTest;
                    return reason.arg(root.shell.titleName(root.shell.blocker));
                }
                visible: root.inController
            }

            ControllerTestPage {
                y: root.metrics.contentTop
                width: parent.width
                height: root.contentBottom - y
                shell: root.shell
                metrics: root.metrics
                controller: root.shell.focusedController
                visible: root.inControllerTest
            }

            ChoicePage {
                y: root.rowsTop
                width: parent.width
                height: root.rowsBottom - y
                metrics: root.metrics
                title: qsTr("Theme")
                rows: root.shell.themes.map((name, i) => ({
                            text: Strings.theme(name),
                            checked: i === root.shell.themeIndex
                        }))
                focusIndex: root.inThemes ? root.shell.settingsPageFocus : -1
                showsFocus: root.showsFocus
                visible: root.inThemes
            }

            ChoicePage {
                y: root.rowsTop
                width: parent.width
                height: root.rowsBottom - y
                metrics: root.metrics
                title: qsTr("Language")
                rows: root.shell.languages.map((name, i) => ({
                            text: name,
                            checked: i === root.shell.languageIndex
                        }))
                focusIndex: root.inLanguages ? root.shell.settingsPageFocus : -1
                showsFocus: root.showsFocus
                visible: root.inLanguages
            }

            ChoicePage {
                y: root.rowsTop
                width: parent.width
                height: root.rowsBottom - y
                metrics: root.metrics
                title: qsTr("Games on the console")
                rows: root.inStorageGames ? root.shell.storageGames.map(game => root.storedGame(game)) : []
                focusIndex: root.inStorageGames ? root.shell.settingsPageFocus : -1
                showsFocus: root.showsFocus
                visible: root.inStorageGames
            }

            ChoicePage {
                y: root.rowsTop
                width: parent.width
                height: root.rowsBottom - y
                metrics: root.metrics
                title: qsTr("Saves without a game")
                rows: root.inKeptSaves ? root.shell.keptSaves.map(save => root.keptSave(save)) : []
                focusIndex: root.inKeptSaves ? root.shell.settingsPageFocus : -1
                showsFocus: root.showsFocus
                visible: root.inKeptSaves
            }

            Item {
                y: root.rowsTop
                width: parent.width
                visible: root.inClock

                UiText {
                    x: root.metrics.rowPadding
                    metrics: root.metrics
                    textStyle: UiText.Heading
                    text: qsTr("Date and time")
                }

                Column {
                    y: root.metrics.headingLine + root.metrics.space4
                    width: parent.width

                    DateRow {
                        width: parent.width
                        shell: root.shell
                        metrics: root.metrics
                        focused: root.inClock && root.shell.settingsPageFocus === Shell.DateRow && root.showsFocus
                    }

                    TimeRow {
                        width: parent.width
                        shell: root.shell
                        metrics: root.metrics
                        focused: root.inClock && root.shell.settingsPageFocus === Shell.TimeRow && root.showsFocus
                    }
                }
            }

            AboutPage {
                y: root.rowsTop
                width: parent.width
                shell: root.shell
                metrics: root.metrics
                visible: root.shell.settingsPlace === Shell.AtAbout
            }

            UiText {
                id: explanation

                x: root.metrics.rowPadding
                y: root.contentBottom - height
                width: parent.width - 2 * x
                visible: root.metrics.narrow && text !== ""
                opacity: root.showsFocus ? 1 : 0
                metrics: root.metrics
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                text: root.focusText
            }
        }
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            contentNudge.play(direction);
        }
    }
}
