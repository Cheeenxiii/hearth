//! The `ShellController` QObject, implemented in `crate::controller`.

use crate::controller::ShellControllerRust;

#[cxx_qt::bridge]
pub mod ffi {
    // SAFETY: Qt's own class, declared as cxx-qt requires for a base class.
    unsafe extern "C++Qt" {
        include!(<QtCore/QAbstractListModel>);
        #[qobject]
        type QAbstractListModel;
    }

    // SAFETY: types from cxx-qt-lib, declared with the headers that define
    // them.
    unsafe extern "C++" {
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qurl.h");
        type QUrl = cxx_qt_lib::QUrl;
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
        type QList_bool = cxx_qt_lib::QList<bool>;
        type QList_u32 = cxx_qt_lib::QList<u32>;
        type QList_QVariant = cxx_qt_lib::QList<cxx_qt_lib::QVariant>;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qmap.h");
        type QMap_QString_QVariant = cxx_qt_lib::QMap<cxx_qt_lib::QMapPair_QString_QVariant>;
    }

    // SAFETY: the shared types of the input bridge, declared with its header.
    #[namespace = "hearth"]
    unsafe extern "C++" {
        include!("hearth-shell/src/bridge/input.cxx.h");
        type DisplayInfo = crate::bridge::input::DisplayInfo;
        type ShellAction = crate::bridge::input::ShellAction;
        type SystemKey = crate::bridge::input::SystemKey;
        type RawButton = crate::bridge::input::RawButton;
        type RawAxis = crate::bridge::input::RawAxis;
    }

    // SAFETY: a type of the text entry bridge, declared with its header.
    #[namespace = "Qt"]
    unsafe extern "C++" {
        include!("hearth-design/src/text_entry_bridge.cxxqt.h");
        type Key = hearth_design::text_entry::HardwareKey;
    }

    // SAFETY: the QObject of the text entry bridge, declared with its header.
    #[namespace = "hearth"]
    unsafe extern "C++" {
        include!("hearth-design/src/text_entry_bridge.cxxqt.h");
        type TextEntryView = hearth_design::text_entry::TextEntryView;
    }

    // SAFETY: an enum of the same header. cxx-qt puts those of a QObject in no
    // namespace.
    unsafe extern "C++" {
        include!("hearth-design/src/text_entry_bridge.cxxqt.h");
        type TouchPhase = hearth_design::text_entry::TouchPhase;
    }

    // SAFETY: the factory is defined in cpp/shell_host.cpp with this
    // signature; it only constructs the object.
    #[namespace = "hearth"]
    unsafe extern "C++" {
        include!("hearth-shell/controller_factory.h");
        #[rust_name = "new_shell_controller"]
        fn newShellController(setup: ShellSetup) -> UniquePtr<ShellController>;
    }

    // SAFETY: the enums of the bridge of hearth-design, declared with its header.
    #[namespace = "hearth::Controller"]
    unsafe extern "C++" {
        include!("hearth-design/src/bridge.cxxqt.h");
        type ButtonLabels = hearth_design::bridge::ButtonLabels;
        type Direction = hearth_design::bridge::Direction;
    }

    /// The state a new `ShellController` takes over.
    #[namespace = "hearth"]
    struct ShellSetup {
        state: Box<ShellControllerRust>,
    }

    // The view's enums, reached in QML as `Shell.<value>`; value names are
    // unique across them.
    #[qml_element]
    qnamespace!("hearth::Shell");

    /// What the primary output shows.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum Screen {
        Starting,
        Home,
        Launching,
        Playing,
        QuickAccess,
        ShuttingDown,
        SettingsScreen,
        FirstBoot,
        ImportScreen,
        InstallerScreen,
        ProfilesScreen,
        AddScreen,
    }

    /// A row of the page "Add".
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum AddRow {
        TransfersRow,
        UsbDriveRow,
    }

    /// What becomes of a transfer. From `TransferNeedsFiles` on, it waits for
    /// the player.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum TransferState {
        TransferWaiting,
        TransferWaitingForNetwork,
        TransferCopying,
        TransferPaused,
        TransferInstalling,
        /// What installs the game starts, to show its questions.
        TransferOpening,
        /// It waits behind home.
        TransferOpen,
        TransferNeedsFiles,
        TransferNeedsDrive,
        TransferNeedsGamesDrive,
        TransferDamaged,
        TransferTooLarge,
        TransferTooRecent,
        TransferDriveUnreadable,
        TransferNotPrepared,
        TransferNeedsAnswer,
        TransferNotInstalled,
    }

    /// An entry of the options of a transfer.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum TransferOption {
        ResumeTransfer,
        ContinueTransfer,
        RetryTransfer,
        AnswerTransfer,
        OpenTransfer,
        PauseTransfer,
        RemoveTransfer,
    }

    /// The round buttons of home: those of its system row, and the current
    /// profile's.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum SystemButton {
        NoButton,
        AddButton,
        SettingsButton,
        PowerButton,
        ProfileButton,
    }

    /// A list of elements that a finger can tap.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum TouchedList {
        CriticalButtons,
        PowerRows,
        DialogButtons,
        WhoPlaysProfiles,
        RecentRow,
        /// The round buttons: the profile's, then those of the system row.
        HomeButtons,
        LibraryTabs,
        LibraryGrid,
    }

    /// Where the focus is on the Profiles screen: on the row of profiles, on
    /// the page of one, or on the pictures, to change its own or to add a
    /// profile.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ProfilesPlace {
        AtProfiles,
        AtProfilePage,
        AtProfilePicture,
        AtNewProfile,
    }

    /// The rows of a profile's page.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ProfileRow {
        ProfileNameRow,
        ProfilePictureRow,
        RemoveProfileRow,
    }

    /// Where the focus is on the Settings screen; on a page, its name.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum SettingsPlace {
        AtSections,
        AtRows,
        AtNetwork,
        AtController,
        AtControllerTest,
        AtPlayerOrder,
        AtPairing,
        AtStorageGames,
        AtKeptSaves,
        AtGamesDrive,
        AtLanguage,
        AtDateAndTime,
        AtUpdateStage,
        AtAbout,
        AtFactoryReset,
    }

    #[qenum]
    #[namespace = "hearth::Shell"]
    enum SettingsSection {
        DisplaySection,
        SoundSection,
        ControllersSection,
        NetworkSection,
        StorageSection,
        RegionSection,
        SystemSection,
    }

    #[qenum]
    #[namespace = "hearth::Shell"]
    enum SettingsRow {
        InterfaceSizeRow,
        ScreenOffRow,
        SleepAfterRow,
        SleepAfterOnTvRow,
        PictureRow,
        SurroundRow,
        FillScreenRow,
        DisplayModeRow,
        ConfirmButtonRow,
        ButtonsInGamesRow,
        VolumeSettingRow,
        InterfaceSoundsRow,
        PairHeadphonesRow,
        /// One for each of `headphones`.
        HeadphonesRow,
        VibrationRow,
        /// One for each of `unpaired_controllers`.
        ControllerRow,
        PlayerOrderRow,
        PairControllerRow,
        /// One for each of `devices`.
        DeviceRow,
        AirplaneModeRow,
        BluetoothRow,
        WiredRow,
        WifiRow,
        /// One for each of `networks`.
        NetworkRow,
        OtherNetworkRow,
        StorageGamesRow,
        SavesRow,
        /// The saves of the games that are not on the console.
        KeptSavesRow,
        SystemDataRow,
        FreeSpaceRow,
        NewGamesPlaceRow,
        /// One for each of `games_drives`.
        GamesDriveRow,
        /// One for each of `disks`.
        DiskRow,
        LanguageRow,
        KeyboardLayoutRow,
        ZoneRow,
        DateAndTimeRow,
        HourCycleRow,
        ReducedMotionRow,
        SystemUpdateRow,
        LookForUpdatesRow,
        AboutRow,
        FactoryResetRow,
    }

    /// The rows of the page of a controller or of a paired device.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ControllerPageRow {
        TestButtonsRow,
        ForgetDeviceRow,
    }

    /// What a network is to the console.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum NetworkStanding {
        NewNetwork,
        /// Joined before, and in range.
        KnownNetwork,
        NetworkOutOfRange,
        ConnectingNetwork,
        ConnectedNetwork,
        /// It needs a user account, which the console cannot give.
        AccountNetwork,
        /// Its protection is too old for the console to join it.
        OutdatedNetwork,
    }

    /// What takes the place of an empty list of networks.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum NetworkSearch {
        NoSearch,
        SearchingNetworks,
        NoNetworkInRange,
    }

    /// Why a network could not be joined.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum JoinError {
        NoJoinError,
        JoinOutOfRange,
        /// No network has the name typed.
        NameNotFound,
        LessProtected,
        NoAddress,
        OtherJoinError,
    }

    #[qenum]
    #[namespace = "hearth::Shell"]
    enum DeviceKind {
        GamepadDevice,
        KeyboardDevice,
        /// Headphones or a speaker.
        AudioDevice,
    }

    /// What a device found is while the console pairs one.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum FoundState {
        ReadyDevice,
        ConnectingDevice,
        /// It waits for the one that connects.
        WaitingDevice,
        FailedDevice,
    }

    /// What the line under the devices found says.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum PairingHint {
        SearchingDevices,
        /// Nothing is found after a while.
        NoDeviceFound,
        /// The device focused could not be paired.
        TryDeviceAgain,
        /// A switch of the device keeps Bluetooth off.
        BluetoothBlocked,
        CannotSearchDevices,
    }

    /// What the page of a drive for games offers.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum DriveAction {
        NoDriveAction,
        EjectDrive,
        ForgetDrive,
    }

    /// The room left on the console's storage.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum StorageRoom {
        EnoughRoom,
        AlmostFull,
        FullStorage,
    }

    /// How a display shows its picture (`lightRequested`).
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum DisplayLight {
        Lit,
        Dimmed,
        Off,
    }

    #[qenum]
    #[namespace = "hearth::Shell"]
    enum InterfaceSize {
        StandardSize,
        LargeSize,
        LargerSize,
    }

    #[qenum]
    #[namespace = "hearth::Shell"]
    enum Picture {
        SharpPicture,
        SoftPicture,
        OriginalPicture,
    }

    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ButtonLayout {
        OriginalLayout,
        MatchingLabels,
    }

    /// `hearth_shell_v1.confirm_choice`.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ConfirmChoice {
        FollowsController,
        AlwaysBottom,
    }

    #[qenum]
    #[namespace = "hearth::Shell"]
    enum Surround {
        BlackBars,
        BlurredPicture,
    }

    /// The tabs of the library.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum LibraryTab {
        GamesTab,
        AppsTab,
    }

    /// The entries of quick access.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum MenuEntry {
        VolumeRow,
        ScreenRow,
        BrightnessRow,
        AirplaneEntry,
        KeyboardEntry,
        ChangeDisc,
        CloseGame,
        SleepEntry,
        PowerEntry,
    }

    /// The entries of a game's options panel.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum GameOption {
        PlayOption,
        DetailsOption,
        ButtonsOption,
        CloseOption,
        RemoveOption,
    }

    /// The layout of the buttons of one game.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum GameLayout {
        ConsoleLayout,
        OriginalGameLayout,
        MatchingGameLayout,
        CustomGameLayout,
    }

    /// A button of the console a game was made for, by the mark on it.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum GameButtonMark {
        MarkA,
        MarkB,
        MarkC,
        MarkX,
        MarkY,
        MarkZ,
        MarkL,
        MarkR,
        MarkMode,
        MarkCross,
        MarkCircle,
        MarkSquare,
        MarkTriangle,
        MarkL1,
        MarkR1,
        MarkL2,
        MarkR2,
        MarkL3,
        MarkR3,
        MarkSelect,
        MarkStart,
    }

    /// What a colour of the drawing of a controller stands for.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum DrawingTone {
        NoTone,
        WellTone,
        CapTone,
        BodyTone,
        EdgeTone,
        OutlineTone,
        SignTone,
    }

    /// The platform a game was made for.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum System {
        GameBoyAdvance,
        FirstGameBoy,
        GameBoyColor,
        Nes,
        SuperNes,
        MegaDrive,
        FirstPlayStation,
        NintendoDs,
        Nintendo3ds,
        PlayStationPortable,
        Pc,
        Native,
    }

    /// The rows of the power menu.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum PowerRow {
        Sleep,
        Restart,
        PowerOff,
    }

    /// Which screens are on beside an external display.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum DisplayMode {
        /// There is no choice: no external display beside a panel of the
        /// console's own.
        NoChoice,
        ExternalScreen,
        ThisScreen,
        BothScreens,
    }

    /// A confirm dialog, over the home window, its options panel or quick
    /// access.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum Dialog {
        NoDialog,
        SwitchDialog,
        CloseDialog,
        RemoveGameDialog,
        GoBackDialog,
        DeletePreviousDialog,
        DeleteSaveDialog,
        ForgetDriveDialog,
        PrepareDriveDialog,
        StopImportDialog,
        ReplaceProgramDialog,
        RemoveTransferDialog,
        OpenInstallerDialog,
        SwitchProfileDialog,
        RemoveProfileDialog,
        EraseDialog,
        InstallDialog,
        ForgetNetworkDialog,
        JoiningDialog,
        JoinFailedDialog,
        ForgetDeviceDialog,
        CompareCodeDialog,
        TypeCodeDialog,
    }

    /// What the Import screen shows.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ImportStep {
        ImportNoDrive,
        ImportReading,
        ImportUnreadable,
        ImportNothingFound,
        ImportSeveralDrives,
        ImportChoose,
        ImportCopy,
        ImportDone,
        ImportDriveRemoved,
        ImportStorageFull,
        ImportHelp,
        /// The page of a recipe.
        ImportRecipe,
        /// What can be supplied for one of its files.
        ImportRecipeFile,
        /// The games of the console that a game found may go into.
        ImportDestination,
    }

    /// A row of the details of a game that opens something.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum DetailsRow {
        AdditionsRow,
        RemoveRow,
    }

    /// What the console has of the program of a recipe.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ProgramStanding {
        NewProgram,
        /// It is in the list of transfers.
        ProgramUnderWay,
        ProgramOnConsole,
    }

    /// Who built a program, according to its recipe.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ProgramBuild {
        OfficialBuild,
        RebuiltBuild,
        ModifiedBuild,
    }

    /// Where a file that the player can supply is.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum SupplyFrom {
        /// There is none.
        FromNowhere,
        /// The console has it since the program was installed.
        FromProgram,
        FromDrive,
        FromGame,
    }

    /// Why a file was not imported.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ImportFailure {
        DamagedFile,
        NeedsNewerHearth,
        NotRecognised,
        EncryptedGame,
        DoesNotGoWith,
        AfterAnother,
        GameOpen,
        ForWhichGame,
        NotInstalled,
        UnreadableFile,
        NoSpace,
        NotCopied,
    }

    /// Why the open game's last save failed.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum SaveError {
        NoSaveError,
        StorageFull,
        OtherSaveError,
    }

    /// What a notice says about its subject.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum NoticeKind {
        Crashed,
        DisplayLost,
        SaveFailed,
        /// The game could not save, for lack of room.
        NotSavedStorageFull,
        /// It could not save, for any other cause.
        NotSaved,
        ClosedUnsaved,
        CrashedUnsaved,
        CrashedUnwatched,
        ContentUnreadable,
        DisplayFailed,
        StartFailed,
        Unresponsive,
        CloseFailed,
        NotRemoved,
        NotWentBack,
        PreviousNotDeleted,
        SaveNotDeleted,
        DriveRemovedInGame,
        /// The game is on the drive named, which is not connected.
        ConnectDrive,
        DriveReady,
        DriveNotPrepared,
        DriveEjected,
        DriveNotEjected,
        DriveNotForgotten,
        GamesDriveUnreadable,
        WaitForDrive,
        DiscNotChanged,
        SleepFailed,
        RestartFailed,
        PowerOffFailed,
        ResetFailed,
        /// The picture moved to the console's panel.
        NowOnThisScreen,
        /// It moved to a display that does not say its name.
        NowOnExternalScreen,
        /// It moved to the display named.
        NowOnDisplay,
        /// The sound moved to the console's speakers.
        SoundOnSpeakers,
        /// It moved to those plugged in.
        SoundOnHeadphones,
        /// It moved to a display that does not say its name.
        SoundOnTv,
        /// It moved to the device or the display named.
        SoundOnDevice,
        SwitchFailed,
        ClockFailed,
        LanguageFailed,
        GamesToImport,
        /// The program named can be installed from a drive.
        ProgramFound,
        ProgramsToInstall,
        NoGamesFound,
        DriveUnreadable,
        DriveRemoved,
        RemovedDuringImport,
        ImportFinished,
        GamesUpdated,
        TransferAdded,
        TransferNeedsPlayer,
        TransferFailed,
        NotEnoughSpace,
        NothingSelected,
        GameBeyondConsole,
        /// The page of a recipe is still reading.
        RecipeBusy,
        RecipeUnreadable,
        /// The drive lacks the file named.
        RecipeLacksDownload,
        /// The player has yet to choose the file named.
        RecipeLacksFile,
        RecipeUnderWay,
        RecipeInstalled,
        /// The program that the console knows is a game, and this one an app, or the
        /// other way.
        RecipeOtherKind,
        RecipeOpen,
        NothingToSupply,
        BeingInstalled,
        WaitForImport,
        ProfileNotAdded,
        ProfileNotChanged,
        ProfileNotRemoved,
        BatteryLow,
        BatteryAlmostEmpty,
        Charging,
        Charged,
        WaitForUpdate,
        WaitForInstallation,
        ConnectToUpdate,
        ConnectToInstall,
        UpdateFound,
        UpdateOnline,
        UpdateDamaged,
        UpdateReady,
        UpdateStopped,
        Updated,
        RolledBack,
        ControllerConnected,
        ControllerDisconnected,
        NetworkNeedsAccount,
        NetworkTooOld,
        NetworkSetsClock,
        WifiBlocked,
        BluetoothOff,
        BluetoothNeeded,
        DeviceConnecting,
        WaitForDevice,
        DeviceNotForgotten,
        CloseToTest,
        CloseFirst,
        GameClosing,
        TestFailed,
    }

    /// What the colour of an icon says.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum Tone {
        InfoTone,
        SuccessTone,
        WarningTone,
        DangerTone,
    }

    /// What the stage of the update shows.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum UpdateStep {
        NoUpdateStep,
        UpdateStageWaiting,
        UpdateStageFound,
        UpdateStageApplying,
        UpdateStageReady,
        UpdateStageStopped,
    }

    /// What the look for an update online came to.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum UpdateSearch {
        NoUpdateSearch,
        SearchingUpdate,
        NoNewerUpdate,
        UpdateSearchFailed,
    }

    /// How the last update ended.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum UpdateEnd {
        NoEnd,
        ReadyToRestart,
        UpdateDriveRemoved,
        UpdateNotDownloaded,
        UpdateFilesDamaged,
        UpdateNotWritten,
    }

    /// What the no-controller layer tells the player.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ControllerPrompt {
        /// Only a cable can bring a controller.
        CableController,
        SearchingController,
        ConnectingController,
        /// Paired, it waits for its first press.
        PressController,
        ControllerFailed,
    }

    #[qenum]
    #[namespace = "hearth::Shell"]
    enum FirstBootStep {
        LanguageStep,
        ControllerStep,
        DateAndTimeStep,
        InterfaceSizeStep,
        ProfileStep,
        GamesStep,
    }

    /// What the installer shows.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum InstallerStep {
        InstallerLanguage,
        InstallerDisk,
        InstallerNoDisk,
        InstallerWriting,
        InstallerDone,
        InstallerFailed,
    }

    /// The rows of the clock, and the button of its step of the first boot.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ClockRow {
        TimeZoneRow,
        DateRow,
        TimeRow,
        TimeFormatRow,
        NextRow,
    }

    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ClockField {
        NoField,
        DayField,
        MonthField,
        YearField,
        HourField,
        MinuteField,
    }

    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ZoneRegion {
        Africa,
        America,
        Antarctica,
        Asia,
        Atlantic,
        Australia,
        Europe,
        Indian,
        Pacific,
        UtcRegion,
    }

    /// `hearth_controller_v1.connection`. The C++ side asserts that the values
    /// match the protocol's.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ControllerConnection {
        UnknownConnection,
        BuiltIn,
        Usb,
        Bluetooth,
    }

    /// What the level indicator shows.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum Level {
        VolumeLevel,
        BrightnessLevel,
    }

    /// What text entry asks for.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum TextSubject {
        NameText,
        PasswordText,
        /// The password of the network to join.
        NetworkPasswordText,
        /// The same, after a wrong one.
        WrongPasswordText,
        /// The name of a network that does not show it.
        NetworkNameText,
    }

    // SAFETY: the declarations below are generated into C++ by cxx-qt and
    // implemented in Rust in this file.
    #[auto_cxx_name]
    #[namespace = "hearth"]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_uncreatable]
        #[base = QAbstractListModel]
        #[qproperty(Screen, screen, READ = screen, NOTIFY = screen_changed)]
        #[qproperty(bool, library_open, READ = library_open, NOTIFY = library_open_changed)]
        #[qproperty(QList_i32, recent_games, READ = recent_games, NOTIFY = recent_games_changed)]
        #[qproperty(i32, recent_focus, READ = recent_focus, NOTIFY = recent_focus_changed)]
        #[qproperty(i32, recent_slots, READ = recent_slots, NOTIFY = recent_slots_changed)]
        #[qproperty(bool, library_tile, READ = library_tile, NOTIFY = library_tile_changed)]
        #[qproperty(i32, library_games, READ = library_games, NOTIFY = library_games_changed)]
        #[qproperty(i32, library_apps, READ = library_apps, NOTIFY = library_apps_changed)]
        #[qproperty(QList_i32, library_tabs, READ = library_tabs, NOTIFY = library_tabs_changed)]
        #[qproperty(LibraryTab, library_tab, READ = library_tab, NOTIFY = library_tab_changed)]
        #[qproperty(i32, library_focus, READ = library_focus, NOTIFY = library_focus_changed)]
        #[qproperty(i32, library_game, READ = library_game, NOTIFY = library_game_changed)]
        #[qproperty(i32, suspended_game, READ = suspended_game, NOTIFY = suspended_game_changed)]
        #[qproperty(i32, session_game, READ = session_game, NOTIFY = session_game_changed)]
        #[qproperty(QMap_QString_QVariant, session_installer, READ = session_installer, NOTIFY = session_installer_changed)]
        #[qproperty(SaveError, save_error, READ = save_error, NOTIFY = save_error_changed)]
        #[qproperty(i32, launched_game, READ = launched_game, NOTIFY = launched_game_changed)]
        #[qproperty(i32, spinner_game, READ = spinner_game, NOTIFY = spinner_game_changed)]
        #[qproperty(bool, launch_cancellable, READ = launch_cancellable, NOTIFY = launch_cancellable_changed)]
        #[qproperty(Dialog, home_dialog, READ = home_dialog, NOTIFY = home_dialog_changed)]
        #[qproperty(i32, home_dialog_focus, READ = home_dialog_focus, NOTIFY = home_dialog_focus_changed)]
        #[qproperty(Dialog, menu_dialog, READ = menu_dialog, NOTIFY = menu_dialog_changed)]
        #[qproperty(i32, menu_dialog_focus, READ = menu_dialog_focus, NOTIFY = menu_dialog_focus_changed)]
        #[qproperty(i32, dialog_target, READ = dialog_target, NOTIFY = dialog_target_changed)]
        #[qproperty(bool, options_open, READ = options_open, NOTIFY = options_open_changed)]
        #[qproperty(bool, details_open, READ = details_open, NOTIFY = details_open_changed)]
        #[qproperty(i32, options_game, READ = options_game, NOTIFY = options_game_changed)]
        #[qproperty(QList_i32, option_entries, READ = option_entries, NOTIFY = option_entries_changed)]
        #[qproperty(i32, option_focus, READ = option_focus, NOTIFY = option_focus_changed)]
        #[qproperty(QMap_QString_QVariant, option_title, READ = option_title, NOTIFY = option_title_changed)]
        #[qproperty(QList_i32, details_rows, READ = details_rows, NOTIFY = additions_changed)]
        #[qproperty(i32, details_focus, READ = details_focus, NOTIFY = additions_changed)]
        #[qproperty(bool, additions_open, READ = additions_open, NOTIFY = additions_changed)]
        #[qproperty(QString, game_version, READ = game_version, NOTIFY = additions_changed)]
        #[qproperty(QList_QVariant, additions, READ = additions, NOTIFY = additions_changed)]
        #[qproperty(i32, additions_first_line, READ = additions_first_line, NOTIFY = additions_changed)]
        #[qproperty(bool, has_previous, READ = has_previous, NOTIFY = additions_changed)]
        #[qproperty(QString, previous_version, READ = previous_version, NOTIFY = additions_changed)]
        #[qproperty(f64, previous_bytes, READ = previous_bytes, NOTIFY = additions_changed)]
        #[qproperty(i32, previous_focus, READ = previous_focus, NOTIFY = additions_changed)]
        #[qproperty(bool, buttons_open, READ = buttons_open, NOTIFY = buttons_page_changed)]
        #[qproperty(GameLayout, game_layout, READ = game_layout, NOTIFY = buttons_page_changed)]
        #[qproperty(QList_QVariant, controller_buttons, READ = controller_buttons, NOTIFY = buttons_page_changed)]
        #[qproperty(i32, buttons_focus, READ = buttons_focus, NOTIFY = buttons_page_changed)]
        #[qproperty(bool, choosing_button, READ = choosing_button, NOTIFY = buttons_page_changed)]
        #[qproperty(QList_QVariant, game_button_choices, READ = game_button_choices, NOTIFY = buttons_page_changed)]
        #[qproperty(i32, button_choice_focus, READ = button_choice_focus, NOTIFY = buttons_page_changed)]
        #[qproperty(bool, menu_over_game, READ = menu_over_game, NOTIFY = menu_over_game_changed)]
        #[qproperty(QList_i32, menu_entries, READ = menu_entries, NOTIFY = menu_entries_changed)]
        #[qproperty(i32, menu_focus, READ = menu_focus, NOTIFY = menu_focus_changed)]
        #[qproperty(QList_i32, disc_numbers, READ = disc_numbers, NOTIFY = discs_changed)]
        #[qproperty(i32, current_disc, READ = current_disc, NOTIFY = discs_changed)]
        #[qproperty(i32, disc_focus, READ = disc_focus, NOTIFY = discs_changed)]
        #[qproperty(bool, request_pending, READ = request_pending, NOTIFY = request_pending_changed)]
        #[qproperty(bool, writing, READ = writing, NOTIFY = writing_changed)]
        #[qproperty(QList_i32, power_rows, READ = power_rows, NOTIFY = power_rows_changed)]
        #[qproperty(i32, power_focus, READ = power_focus, NOTIFY = power_focus_changed)]
        #[qproperty(i32, critical_focus, READ = critical_focus, NOTIFY = critical_focus_changed)]
        #[qproperty(bool, system_layer_open, READ = system_layer_open, NOTIFY = system_layer_open_changed)]
        #[qproperty(bool, critical_in_front, READ = critical_in_front, NOTIFY = critical_in_front_changed)]
        #[qproperty(i32, critical_seconds, READ = critical_seconds, NOTIFY = critical_seconds_changed)]
        #[qproperty(i32, critical_request, READ = critical_request, NOTIFY = critical_request_changed)]
        #[qproperty(bool, critical_over_game, READ = critical_over_game, NOTIFY = critical_over_game_changed)]
        #[qproperty(bool, lost_dialog_open, READ = lost_dialog_open, NOTIFY = lost_dialog_open_changed)]
        #[qproperty(bool, lost_dialog_over_power_menu, READ = lost_dialog_over_power_menu, NOTIFY = lost_dialog_over_power_menu_changed)]
        #[qproperty(QList_i32, lost_players, READ = lost_players, NOTIFY = lost_players_changed)]
        #[qproperty(bool, layers_over_game, READ = layers_over_game, NOTIFY = layers_over_game_changed)]
        #[qproperty(i32, volume, READ = volume, NOTIFY = volume_changed)]
        #[qproperty(bool, muted, READ = muted, NOTIFY = muted_changed)]
        #[qproperty(i32, battery_percent, READ = battery_percent, NOTIFY = battery_changed)]
        #[qproperty(bool, battery_charging, READ = battery_charging, NOTIFY = battery_changed)]
        #[qproperty(Tone, battery_tone, READ = battery_tone, NOTIFY = battery_changed)]
        #[qproperty(i32, brightness, READ = brightness, NOTIFY = brightness_changed)]
        #[qproperty(i32, session_seconds, READ = session_seconds, NOTIFY = session_seconds_changed)]
        #[qproperty(i32, played_seconds, READ = played_seconds, NOTIFY = played_seconds_changed)]
        #[qproperty(DisplayMode, screen_choice, READ = screen_choice, NOTIFY = screen_choice_changed)]
        #[qproperty(DisplayMode, display_mode, READ = display_mode, NOTIFY = display_mode_changed)]
        #[qproperty(QList_QVariant, notices, READ = notices, NOTIFY = notices_changed)]
        #[qproperty(Level, indicator_level, READ = indicator_level, NOTIFY = indicator_level_changed)]
        #[qproperty(i32, indicator_percent, READ = indicator_percent, NOTIFY = indicator_percent_changed)]
        #[qproperty(bool, indicator_muted, READ = indicator_muted, NOTIFY = indicator_muted_changed)]
        #[qproperty(bool, indicator_shown, READ = indicator_shown, NOTIFY = indicator_shown_changed)]
        #[qproperty(QList_i32, players, READ = players, NOTIFY = players_changed)]
        #[qproperty(bool, no_controller_open, READ = no_controller_open, NOTIFY = no_controller_open_changed)]
        #[qproperty(bool, touch_dismisses, READ = touch_dismisses, NOTIFY = touch_dismisses_changed)]
        #[qproperty(bool, touch_acts, READ = touch_acts, NOTIFY = touch_acts_changed)]
        #[qproperty(bool, focus_hidden, READ = focus_hidden, NOTIFY = focus_hidden_changed)]
        #[qproperty(ControllerPrompt, controller_prompt, READ = controller_prompt, NOTIFY = controller_prompt_changed)]
        #[qproperty(QString, prompted_controller, READ = prompted_controller, NOTIFY = prompted_controller_changed)]
        #[qproperty(ButtonLabels, button_labels, READ = button_labels, NOTIFY = button_labels_changed)]
        #[qproperty(bool, confirms_right, READ = confirms_right, NOTIFY = confirms_right_changed)]
        #[qproperty(QMap_QString_QVariant, controller_drawing, READ = controller_drawing, NOTIFY = button_labels_changed)]
        #[qproperty(SystemButton, system_focus, READ = system_focus, NOTIFY = system_focus_changed)]
        #[qproperty(bool, first_boot_open, READ = first_boot_open, NOTIFY = first_boot_open_changed)]
        #[qproperty(FirstBootStep, first_boot_step, READ = first_boot_step, NOTIFY = first_boot_step_changed)]
        #[qproperty(i32, first_boot_focus, READ = first_boot_focus, NOTIFY = first_boot_focus_changed)]
        #[qproperty(i32, first_boot_games, READ = first_boot_games, NOTIFY = first_boot_games_changed)]
        #[qproperty(bool, first_boot_help, READ = first_boot_help, NOTIFY = first_boot_help_changed)]
        #[qproperty(i32, first_boot_steps, READ = first_boot_steps, CONSTANT)]
        #[qproperty(QList_i32, interface_sizes, READ = interface_sizes, CONSTANT)]
        #[qproperty(bool, installer_open, READ = installer_open, NOTIFY = installer_changed)]
        #[qproperty(InstallerStep, installer_step, READ = installer_step, NOTIFY = installer_changed)]
        #[qproperty(i32, installer_focus, READ = installer_focus, NOTIFY = installer_changed)]
        #[qproperty(QList_QVariant, installer_disks, READ = installer_disks, NOTIFY = installer_changed)]
        #[qproperty(i32, installer_chosen, READ = installer_chosen, NOTIFY = installer_changed)]
        #[qproperty(i32, installer_percent, READ = installer_percent, NOTIFY = installer_changed)]
        #[qproperty(bool, installation_needs_charger, READ = installation_needs_charger, NOTIFY = installer_changed)]
        #[qproperty(QStringList, languages, READ = languages, CONSTANT)]
        #[qproperty(i32, language_index, READ = language_index, NOTIFY = language_changed)]
        #[qproperty(QList_QVariant, controllers, READ = controllers, NOTIFY = controllers_changed)]
        #[qproperty(QString, time_zone, READ = time_zone, NOTIFY = time_zone_changed)]
        #[qproperty(bool, network_sets_clock, READ = network_sets_clock, NOTIFY = network_sets_clock_changed)]
        #[qproperty(bool, twelve_hour, READ = twelve_hour, NOTIFY = twelve_hour_changed)]
        #[qproperty(QList_i32, zone_regions, READ = zone_regions, NOTIFY = zone_regions_changed)]
        #[qproperty(i32, zone_region, READ = zone_region, NOTIFY = zone_region_changed)]
        #[qproperty(QList_QVariant, zone_cities, READ = zone_cities, NOTIFY = zone_cities_changed)]
        #[qproperty(i32, zone_city, READ = zone_city, NOTIFY = zone_city_changed)]
        #[qproperty(i32, zone_current_city, READ = zone_current_city, NOTIFY = zone_current_city_changed)]
        #[qproperty(ClockField, edited_field, READ = edited_field, NOTIFY = edited_field_changed)]
        #[qproperty(QList_i32, edited_values, READ = edited_values, NOTIFY = edited_values_changed)]
        #[qproperty(bool, settings_open, READ = settings_open, NOTIFY = settings_open_changed)]
        #[qproperty(SettingsPlace, settings_place, READ = settings_place, NOTIFY = settings_place_changed)]
        #[qproperty(UpdateStep, update_step, READ = update_step, NOTIFY = update_changed)]
        #[qproperty(QString, update_version, READ = update_version, NOTIFY = update_changed)]
        #[qproperty(i32, update_percent, READ = update_percent, NOTIFY = update_changed)]
        #[qproperty(bool, update_needs_charger, READ = update_needs_charger, NOTIFY = update_changed)]
        #[qproperty(bool, update_damaged, READ = update_damaged, NOTIFY = update_changed)]
        #[qproperty(bool, update_online, READ = update_online, NOTIFY = update_changed)]
        #[qproperty(UpdateSearch, update_search, READ = update_search, NOTIFY = update_changed)]
        #[qproperty(UpdateEnd, update_end, READ = update_end, NOTIFY = update_changed)]
        #[qproperty(SettingsSection, settings_section, READ = settings_section, NOTIFY = settings_section_changed)]
        #[qproperty(QList_i32, settings_rows, READ = settings_rows, NOTIFY = settings_rows_changed)]
        #[qproperty(i32, settings_focus, READ = settings_focus, NOTIFY = settings_focus_changed)]
        #[qproperty(i32, settings_page_focus, READ = settings_page_focus, NOTIFY = settings_page_focus_changed)]
        #[qproperty(bool, add_open, READ = add_open, NOTIFY = add_changed)]
        #[qproperty(i32, add_programs, READ = add_programs, NOTIFY = add_changed)]
        #[qproperty(bool, transfers_open, READ = transfers_open, NOTIFY = add_changed)]
        #[qproperty(QList_i32, add_rows, READ = add_rows, NOTIFY = add_changed)]
        #[qproperty(i32, add_focus, READ = add_focus, NOTIFY = add_changed)]
        #[qproperty(i32, add_new_games, READ = add_new_games, NOTIFY = add_changed)]
        #[qproperty(QList_QVariant, transfers, READ = transfers, NOTIFY = add_changed)]
        #[qproperty(i32, transfer_focus, READ = transfer_focus, NOTIFY = add_changed)]
        #[qproperty(bool, transfer_options_open, READ = transfer_options_open, NOTIFY = add_changed)]
        #[qproperty(QMap_QString_QVariant, option_transfer, READ = option_transfer, NOTIFY = add_changed)]
        #[qproperty(QList_i32, transfer_options, READ = transfer_options, NOTIFY = add_changed)]
        #[qproperty(i32, transfer_option_focus, READ = transfer_option_focus, NOTIFY = add_changed)]
        #[qproperty(bool, import_open, READ = import_open, NOTIFY = import_changed)]
        #[qproperty(ImportStep, import_step, READ = import_step, NOTIFY = import_changed)]
        #[qproperty(QList_QVariant, import_drives, READ = import_drives, NOTIFY = import_changed)]
        #[qproperty(QString, import_drive, READ = import_drive, NOTIFY = import_changed)]
        #[qproperty(i32, import_checked, READ = import_checked, NOTIFY = import_changed)]
        #[qproperty(i32, import_scan, READ = import_scan, NOTIFY = import_changed)]
        #[qproperty(i32, import_found, READ = import_found, NOTIFY = import_changed)]
        #[qproperty(i32, import_new, READ = import_new, NOTIFY = import_changed)]
        #[qproperty(QList_bool, import_included, READ = import_included, NOTIFY = import_changed)]
        #[qproperty(i32, import_focus, READ = import_focus, NOTIFY = import_changed)]
        #[qproperty(i32, import_selected, READ = import_selected, NOTIFY = import_changed)]
        #[qproperty(f64, import_selected_bytes, READ = import_selected_bytes, NOTIFY = import_changed)]
        #[qproperty(f64, import_needed_bytes, READ = import_needed_bytes, NOTIFY = import_changed)]
        #[qproperty(f64, import_free_bytes, READ = import_free_bytes, NOTIFY = import_changed)]
        #[qproperty(bool, import_fits, READ = import_fits, NOTIFY = import_changed)]
        #[qproperty(i32, import_games, READ = import_games, NOTIFY = import_changed)]
        #[qproperty(i32, import_copying, READ = import_copying, NOTIFY = import_changed)]
        #[qproperty(i32, import_index, READ = import_index, NOTIFY = import_changed)]
        #[qproperty(f64, import_copied_bytes, READ = import_copied_bytes, NOTIFY = import_changed)]
        #[qproperty(f64, import_total_bytes, READ = import_total_bytes, NOTIFY = import_changed)]
        #[qproperty(i32, import_remaining_seconds, READ = import_remaining_seconds, NOTIFY = import_changed)]
        #[qproperty(bool, imports_to_drive, READ = imports_to_drive, NOTIFY = import_changed)]
        #[qproperty(bool, import_lost_drive, READ = import_lost_drive, NOTIFY = import_changed)]
        #[qproperty(i32, import_imported, READ = import_imported, NOTIFY = import_changed)]
        #[qproperty(i32, import_updated, READ = import_updated, NOTIFY = import_changed)]
        #[qproperty(i32, import_already, READ = import_already, NOTIFY = import_changed)]
        #[qproperty(i32, import_held, READ = import_held, NOTIFY = import_changed)]
        #[qproperty(i32, import_failures, READ = import_failures, NOTIFY = import_changed)]
        #[qproperty(i32, import_first_line, READ = import_first_line, NOTIFY = import_changed)]
        #[qproperty(QList_i32, import_programs, READ = import_programs, NOTIFY = import_changed)]
        #[qproperty(QList_i32, import_goes_into, READ = import_goes_into, NOTIFY = import_changed)]
        #[qproperty(bool, found_may_go_into_a_game, READ = found_may_go_into_a_game, NOTIFY = import_changed)]
        #[qproperty(i32, destination_find, READ = destination_find, NOTIFY = import_changed)]
        #[qproperty(QList_i32, destinations, READ = destinations, NOTIFY = import_changed)]
        #[qproperty(i32, destination_focus, READ = destination_focus, NOTIFY = import_changed)]
        #[qproperty(QMap_QString_QVariant, recipe, READ = recipe, NOTIFY = import_changed)]
        #[qproperty(QList_QVariant, recipe_files, READ = recipe_files, NOTIFY = import_changed)]
        #[qproperty(QList_QVariant, recipe_supplies, READ = recipe_supplies, NOTIFY = import_changed)]
        #[qproperty(i32, recipe_focus, READ = recipe_focus, NOTIFY = import_changed)]
        #[qproperty(QList_QVariant, profiles, READ = profiles, NOTIFY = profiles_changed)]
        #[qproperty(i32, current_profile, READ = current_profile, NOTIFY = profiles_changed)]
        #[qproperty(bool, profiles_open, READ = profiles_open, NOTIFY = profiles_changed)]
        #[qproperty(ProfilesPlace, profiles_place, READ = profiles_place, NOTIFY = profiles_changed)]
        #[qproperty(i32, profile_focus, READ = profile_focus, NOTIFY = profiles_changed)]
        #[qproperty(i32, profile_spinner, READ = profile_spinner, NOTIFY = profiles_changed)]
        #[qproperty(bool, add_profile_tile, READ = add_profile_tile, NOTIFY = profiles_changed)]
        #[qproperty(QMap_QString_QVariant, chosen_profile, READ = chosen_profile, NOTIFY = profiles_changed)]
        #[qproperty(QList_i32, profile_rows, READ = profile_rows, NOTIFY = profiles_changed)]
        #[qproperty(i32, profile_row_focus, READ = profile_row_focus, NOTIFY = profiles_changed)]
        #[qproperty(QStringList, avatar_tabs, READ = avatar_tabs, CONSTANT)]
        #[qproperty(i32, avatar_tab, READ = avatar_tab, NOTIFY = profiles_changed)]
        #[qproperty(i32, avatar_focus, READ = avatar_focus, NOTIFY = profiles_changed)]
        #[qproperty(QString, avatar_marked, READ = avatar_marked, NOTIFY = profiles_changed)]
        #[qproperty(i32, who_plays_focus, READ = who_plays_focus, NOTIFY = profiles_changed)]
        #[qproperty(i32, who_plays_marked, READ = who_plays_marked, NOTIFY = profiles_changed)]
        #[qproperty(InterfaceSize, interface_size, READ = interface_size, NOTIFY = interface_size_changed)]
        #[qproperty(f64, ui_scale, READ = ui_scale, NOTIFY = ui_scale_changed)]
        #[qproperty(i32, screen_off_minutes, READ = screen_off_minutes, NOTIFY = screen_off_minutes_changed)]
        #[qproperty(i32, sleep_minutes, READ = sleep_minutes, NOTIFY = sleep_minutes_changed)]
        #[qproperty(i32, sleep_on_tv_minutes, READ = sleep_on_tv_minutes, NOTIFY = sleep_on_tv_minutes_changed)]
        #[qproperty(Picture, picture, READ = picture, NOTIFY = picture_changed)]
        #[qproperty(Surround, surround, READ = surround, NOTIFY = surround_changed)]
        #[qproperty(bool, fill_screen, READ = fill_screen, NOTIFY = fill_screen_changed)]
        #[qproperty(TextSubject, text_subject, READ = text_subject, NOTIFY = text_subject_changed)]
        #[qproperty(ConfirmChoice, confirm_choice, READ = confirm_choice, NOTIFY = confirm_choice_changed)]
        #[qproperty(ButtonLayout, buttons_in_games, READ = buttons_in_games, NOTIFY = buttons_in_games_changed)]
        #[qproperty(bool, interface_sounds, READ = interface_sounds, NOTIFY = interface_sounds_changed)]
        #[qproperty(QString, keyboard_layout, READ = keyboard_layout, NOTIFY = keyboard_layout_changed)]
        #[qproperty(bool, vibration, READ = vibration, NOTIFY = vibration_changed)]
        #[qproperty(bool, reduced_motion, READ = reduced_motion, NOTIFY = reduced_motion_changed)]
        #[qproperty(bool, look_for_updates, READ = look_for_updates, NOTIFY = look_for_updates_changed)]
        #[qproperty(QList_i32, settings_sections, READ = settings_sections, NOTIFY = settings_sections_changed)]
        #[qproperty(bool, wired_on, READ = wired_on, NOTIFY = network_changed)]
        #[qproperty(bool, wired_connected, READ = wired_connected, NOTIFY = network_changed)]
        #[qproperty(bool, wifi_on, READ = wifi_on, NOTIFY = network_changed)]
        #[qproperty(bool, wifi_blocked, READ = wifi_blocked, NOTIFY = network_changed)]
        #[qproperty(bool, wifi_connected, READ = wifi_connected, NOTIFY = network_changed)]
        #[qproperty(QList_QVariant, networks, READ = networks, NOTIFY = network_changed)]
        #[qproperty(NetworkSearch, network_search, READ = network_search, NOTIFY = network_changed)]
        #[qproperty(QString, joined_network, READ = joined_network, NOTIFY = network_changed)]
        #[qproperty(bool, looks_for_name, READ = looks_for_name, NOTIFY = network_changed)]
        #[qproperty(JoinError, join_error, READ = join_error, NOTIFY = network_changed)]
        #[qproperty(f64, storage_games_size, READ = storage_games_size, NOTIFY = storage_changed)]
        #[qproperty(QList_i32, storage_games, READ = storage_games, NOTIFY = storage_changed)]
        #[qproperty(f64, storage_saves, READ = storage_saves, NOTIFY = storage_changed)]
        #[qproperty(f64, storage_other, READ = storage_other, NOTIFY = storage_changed)]
        #[qproperty(f64, storage_free, READ = storage_free, NOTIFY = storage_changed)]
        #[qproperty(f64, storage_total, READ = storage_total, NOTIFY = storage_changed)]
        #[qproperty(StorageRoom, storage_room, READ = storage_room, NOTIFY = storage_changed)]
        #[qproperty(QList_QVariant, kept_saves, READ = kept_saves, NOTIFY = storage_changed)]
        #[qproperty(QMap_QString_QVariant, asked_save, READ = asked_save, NOTIFY = storage_changed)]
        #[qproperty(QList_i32, away_games, READ = away_games, NOTIFY = drives_changed)]
        #[qproperty(QList_QVariant, games_drives, READ = games_drives, NOTIFY = drives_changed)]
        #[qproperty(i32, page_drive, READ = page_drive, NOTIFY = drives_changed)]
        #[qproperty(i32, new_games_drive, READ = new_games_drive, NOTIFY = drives_changed)]
        #[qproperty(QList_QVariant, disks, READ = disks, NOTIFY = drives_changed)]
        #[qproperty(QMap_QString_QVariant, forgotten_drive, READ = forgotten_drive, NOTIFY = drives_changed)]
        #[qproperty(QMap_QString_QVariant, asked_disk, READ = asked_disk, NOTIFY = drives_changed)]
        #[qproperty(bool, airplane_mode, READ = airplane_mode, NOTIFY = devices_changed)]
        #[qproperty(bool, bluetooth_on, READ = bluetooth_on, NOTIFY = devices_changed)]
        #[qproperty(bool, bluetooth_needed, READ = bluetooth_needed, NOTIFY = devices_changed)]
        #[qproperty(QList_QVariant, devices, READ = devices, NOTIFY = devices_changed)]
        #[qproperty(QList_QVariant, headphones, READ = headphones, NOTIFY = devices_changed)]
        #[qproperty(QList_QVariant, found_devices, READ = found_devices, NOTIFY = devices_changed)]
        #[qproperty(i32, found_focus, READ = found_focus, NOTIFY = devices_changed)]
        #[qproperty(PairingHint, pairing_hint, READ = pairing_hint, NOTIFY = devices_changed)]
        #[qproperty(QString, coded_device, READ = coded_device, NOTIFY = devices_changed)]
        #[qproperty(QString, pairing_code, READ = pairing_code, NOTIFY = devices_changed)]
        #[qproperty(QList_QVariant, unpaired_controllers, READ = unpaired_controllers, NOTIFY = connected_changed)]
        #[qproperty(QList_i32, controller_page_rows, READ = controller_page_rows, NOTIFY = connected_changed)]
        #[qproperty(QMap_QString_QVariant, focused_controller, READ = focused_controller, NOTIFY = connected_changed)]
        #[qproperty(i32, blocker, READ = blocker, NOTIFY = connected_changed)]
        #[qproperty(bool, blocker_closes, READ = blocker_closes, NOTIFY = connected_changed)]
        #[qproperty(i32, player_order_length, READ = player_order_length, NOTIFY = connected_changed)]
        #[qproperty(QStringList, player_order, READ = player_order, NOTIFY = connected_changed)]
        #[qproperty(QList_i32, test_held, READ = test_held, NOTIFY = test_changed)]
        #[qproperty(QList_i32, test_axes, READ = test_axes, NOTIFY = test_changed)]
        #[qproperty(QString, console_version, READ = console_version, CONSTANT)]
        #[qproperty(QString, game_extensions, READ = game_extensions, NOTIFY = library_opened)]
        #[qproperty(QString, processor, READ = processor, CONSTANT)]
        #[qproperty(i32, memory_gb, READ = memory_gb, CONSTANT)]
        #[qproperty(*mut TextEntryView, text_entry, READ = text_entry, CONSTANT)]
        #[qproperty(*mut TextEntryView, program_keyboard, READ = program_keyboard, CONSTANT)]
        #[qproperty(bool, program_keyboard_at_top, READ = program_keyboard_at_top, NOTIFY = program_keyboard_at_top_changed)]
        type ShellController = super::ShellControllerRust;

        fn screen(self: &ShellController) -> Screen;
        /// Whether home shows the library grid rather than the recent row.
        fn library_open(self: &ShellController) -> bool;
        /// The games of the recent row; empty slots follow them.
        fn recent_games(self: &ShellController) -> QList_i32;
        /// A position in the recent row, of `recentSlots` elements.
        fn recent_focus(self: &ShellController) -> i32;
        /// The elements of the recent row: its slots, then the Library
        /// tile when there is one.
        fn recent_slots(self: &ShellController) -> i32;
        /// Whether the recent row ends with the Library tile.
        fn library_tile(self: &ShellController) -> bool;
        fn library_games(self: &ShellController) -> i32;
        fn library_apps(self: &ShellController) -> i32;
        /// The tabs that hold something, of which `library_tab` shows.
        fn library_tabs(self: &ShellController) -> QList_i32;
        fn library_tab(self: &ShellController) -> LibraryTab;
        fn library_focus(self: &ShellController) -> i32;
        /// The game at `library_focus`; -1 without one.
        fn library_game(self: &ShellController) -> i32;
        /// The game A resumes; -1 for none.
        fn suspended_game(self: &ShellController) -> i32;
        /// The game whose unit is alive, whatever it does; -1 for none.
        fn session_game(self: &ShellController) -> i32;
        /// The transfer whose questions the player answers, as in `transfers`; empty
        /// for none.
        fn session_installer(self: &ShellController) -> QMap_QString_QVariant;
        fn save_error(self: &ShellController) -> SaveError;
        /// The game that home has given way to: launching, in front, or under
        /// quick access; -1 for none.
        fn launched_game(self: &ShellController) -> i32;
        /// The game whose tile shows the spinner; -1 for none.
        fn spinner_game(self: &ShellController) -> i32;
        /// Whether B cancels the launch: once its spinner shows.
        fn launch_cancellable(self: &ShellController) -> bool;
        /// The dialog over the home window, kept under quick access.
        fn home_dialog(self: &ShellController) -> Dialog;
        /// 0 for the safe button, 1 for the other.
        fn home_dialog_focus(self: &ShellController) -> i32;
        /// The dialog over quick access.
        fn menu_dialog(self: &ShellController) -> Dialog;
        /// 0 for the safe button, 1 for the other.
        fn menu_dialog_focus(self: &ShellController) -> i32;
        /// The game that a switch dialog or "Who's playing?" would start; it
        /// stands while they fade out, and is -1 before the first.
        fn dialog_target(self: &ShellController) -> i32;
        /// Whether the options panel of a game is open over home, under quick
        /// access or not.
        fn options_open(self: &ShellController) -> bool;
        /// Whether the details page of that game is open over the panel.
        fn details_open(self: &ShellController) -> bool;
        /// The game of the panel; once it has closed, the last one.
        fn options_game(self: &ShellController) -> i32;
        /// The entries of the panel, as `GameOption` values.
        fn option_entries(self: &ShellController) -> QList_i32;
        /// The focused entry of `optionEntries`.
        fn option_focus(self: &ShellController) -> i32;
        /// What the panel and the details page tell of the game: `{ system:
        /// System, size: int, added: int, playSeconds: int, lastPlayed: int }`,
        /// sizes in bytes and moments in milliseconds since the Unix epoch,
        /// without `lastPlayed` for a game never played.
        fn option_title(self: &ShellController) -> QMap_QString_QVariant;
        /// The rows of the details that open something, as `DetailsRow` values.
        fn details_rows(self: &ShellController) -> QList_i32;
        /// The place of the focused one; -1 without any.
        fn details_focus(self: &ShellController) -> i32;
        /// Whether the page of what was added to the game is open over its details.
        fn additions_open(self: &ShellController) -> bool;
        /// The version of the game; empty when it is not known.
        fn game_version(self: &ShellController) -> QString;
        /// What was added to the game, the oldest first: `{ name: string, version:
        /// string, added: int }` each, the version empty when it is not known, and the
        /// moment in milliseconds since the Unix epoch.
        fn additions(self: &ShellController) -> QList_QVariant;
        /// The first of them that shows.
        fn additions_first_line(self: &ShellController) -> i32;
        /// Whether the game can go back to a previous version. Once it cannot, the rest
        /// tells of the last one.
        fn has_previous(self: &ShellController) -> bool;
        /// Its version; empty when it is not known.
        fn previous_version(self: &ShellController) -> QString;
        /// The bytes that deleting it frees.
        fn previous_bytes(self: &ShellController) -> f64;
        /// 0 for the row that goes back to it, and 1 for the one that deletes it.
        fn previous_focus(self: &ShellController) -> i32;
        /// Whether the page of the buttons of that game is open over the panel;
        /// once it has closed, the rest tells what it showed last.
        fn buttons_open(self: &ShellController) -> bool;
        fn game_layout(self: &ShellController) -> GameLayout;
        /// The buttons of the controller, each `{ place: ControllerButton, mark:
        /// GameButtonMark, left: bool }`: what it does in the game, -1 for
        /// nothing, and whether it is on the left of the drawing.
        fn controller_buttons(self: &ShellController) -> QList_QVariant;
        /// The focused button of `controllerButtons`; -1 for the layout.
        fn buttons_focus(self: &ShellController) -> i32;
        /// Whether the list of what the focused button can do is open.
        fn choosing_button(self: &ShellController) -> bool;
        /// That list: the buttons of the game's console, each `{ mark:
        /// GameButtonMark, place: ControllerButton }`.
        fn game_button_choices(self: &ShellController) -> QList_QVariant;
        /// The focused one of `gameButtonChoices`; -1 while the list is closed.
        fn button_choice_focus(self: &ShellController) -> i32;
        /// Whether quick access shows over the game in front.
        fn menu_over_game(self: &ShellController) -> bool;
        /// The entries quick access shows, as `MenuEntry` values.
        fn menu_entries(self: &ShellController) -> QList_i32;
        /// The focused entry of `menuEntries`; -1 for none.
        fn menu_focus(self: &ShellController) -> i32;
        /// The number on each disc of the game in front; none for a game of one.
        fn disc_numbers(self: &ShellController) -> QList_i32;
        /// The place in `discNumbers` of the disc in the drive.
        fn current_disc(self: &ShellController) -> i32;
        /// The focused place of `discNumbers`; -1 while their list is closed.
        fn disc_focus(self: &ShellController) -> i32;
        /// Whether the menu or the dialog that asked something of the system
        /// waits for the answer, its choices held.
        fn request_pending(self: &ShellController) -> bool;
        /// Whether an import copies or an update is applied.
        fn writing(self: &ShellController) -> bool;
        /// The rows of the power menu, as `PowerRow` values.
        fn power_rows(self: &ShellController) -> QList_i32;
        /// The focused row of `powerRows`; -1 while the power menu is closed.
        fn power_focus(self: &ShellController) -> i32;
        /// The focused button of the critical battery dialog; -1 while it is
        /// closed.
        fn critical_focus(self: &ShellController) -> i32;
        /// Whether the power menu or a dialog that an event of the system opens
        /// is open, over the screen and its own layers.
        fn system_layer_open(self: &ShellController) -> bool;
        /// Whether the dialog of a critical battery is the topmost layer.
        fn critical_in_front(self: &ShellController) -> bool;
        /// The seconds before the console sleeps or powers off.
        fn critical_seconds(self: &ShellController) -> i32;
        /// What the dialog leads to, as a `PowerRow` value; -1 during a write,
        /// when it leads to nothing and only its last button shows.
        fn critical_request(self: &ShellController) -> i32;
        /// Whether a game is paused under the dialog.
        fn critical_over_game(self: &ShellController) -> bool;
        /// Whether the dialog about the controllers that went during the game is
        /// open.
        fn lost_dialog_open(self: &ShellController) -> bool;
        /// Whether no power menu is over that dialog.
        fn lost_dialog_over_power_menu(self: &ShellController) -> bool;
        /// The numbers of their players, from 1.
        fn lost_players(self: &ShellController) -> QList_i32;
        /// Whether the power menu or a dialog of the system is over the game
        /// without quick access, in whose window they show.
        fn layers_over_game(self: &ShellController) -> bool;
        /// In percent; -1 without an output.
        fn volume(self: &ShellController) -> i32;
        fn muted(self: &ShellController) -> bool;
        /// The charge of the console's battery; -1 on a console without one.
        fn battery_percent(self: &ShellController) -> i32;
        fn battery_charging(self: &ShellController) -> bool;
        /// Warns of a low battery, then of one almost empty.
        fn battery_tone(self: &ShellController) -> Tone;
        /// In percent; -1 while no panel with a backlight is on.
        fn brightness(self: &ShellController) -> i32;
        /// How long the open game has been played since it started, as
        /// read when quick access last opened over it or it last paused.
        fn session_seconds(self: &ShellController) -> i32;
        /// How long the open game has been played in all, this session
        /// included.
        fn played_seconds(self: &ShellController) -> i32;
        /// The mode the Screen rows show, before it applies.
        fn screen_choice(self: &ShellController) -> DisplayMode;
        /// The mode the screens are in.
        fn display_mode(self: &ShellController) -> DisplayMode;
        /// As they stack, from the top, each `{ kind: NoticeKind, tone:
        /// Tone, subject: int, name: string, count: int, others: int }`:
        /// `subject` identifies the notice, and `name` is the game's title,
        /// the display's name or the battery's percentage, empty without one.
        fn notices(self: &ShellController) -> QList_QVariant;
        /// The level of the indicator, or the one it last showed.
        fn indicator_level(self: &ShellController) -> Level;
        /// The value of that level, negative while there is none.
        fn indicator_percent(self: &ShellController) -> i32;
        /// Whether the indicator shows the volume muted.
        fn indicator_muted(self: &ShellController) -> bool;
        /// Whether the level indicator shows, in the place of the notices.
        fn indicator_shown(self: &ShellController) -> bool;
        /// The player numbers of the connected controllers, in order.
        fn players(self: &ShellController) -> QList_i32;
        /// Whether the no-controller layer is open, in whose window the critical
        /// battery dialog then shows.
        fn no_controller_open(self: &ShellController) -> bool;
        /// Whether a tap closes that layer.
        fn touch_dismisses(self: &ShellController) -> bool;
        /// Whether the last finger down may act, and scroll: not one that woke
        /// the console, nor after a press.
        fn touch_acts(self: &ShellController) -> bool;
        /// Whether a finger scrolled the focus of home out of view, until a
        /// press.
        fn focus_hidden(self: &ShellController) -> bool;
        fn controller_prompt(self: &ShellController) -> ControllerPrompt;
        /// The name of the controller that the prompt is about; empty without
        /// one.
        fn prompted_controller(self: &ShellController) -> QString;
        fn button_labels(self: &ShellController) -> ButtonLabels;
        /// Whether the right button of that controller confirms, and not the
        /// bottom one.
        fn confirms_right(self: &ShellController) -> bool;
        /// The drawing of the controller with these labels, in units of its
        /// own: `{ left, top, width, height: int, shapes: [{ button:
        /// ControllerButton, path: string, fill: DrawingTone, stroke:
        /// DrawingTone }], lines: [{ button: ControllerButton, x, y: int }],
        /// leftTurn, rightTurn, directionsX, directionsY, faceX, faceY,
        /// faceRadius, faceLineX, faceLineY: int }`. The button of a shape is
        /// -1 for none, `lines` tells where the line of each button ends, and
        /// the turns where those of the select and start buttons turn down.
        fn controller_drawing(self: &ShellController) -> QMap_QString_QVariant;
        /// The focused round button of home; `NoButton` while the focus is
        /// elsewhere.
        fn system_focus(self: &ShellController) -> SystemButton;
        /// Whether the first boot shows, under quick access or not.
        fn first_boot_open(self: &ShellController) -> bool;
        /// The step that shows, or showed last.
        fn first_boot_step(self: &ShellController) -> FirstBootStep;
        /// The focused element of the step, from the top. On the date and time step, a `ClockRow`.
        fn first_boot_focus(self: &ShellController) -> i32;
        /// How many new games the USB drives hold; the last step offers to import
        /// them while there are any.
        fn first_boot_games(self: &ShellController) -> i32;
        /// Whether the help on preparing a drive shows over the last step.
        fn first_boot_help(self: &ShellController) -> bool;
        fn first_boot_steps(self: &ShellController) -> i32;
        /// The sizes of the interface, as `InterfaceSize` values.
        fn interface_sizes(self: &ShellController) -> QList_i32;
        fn installer_open(self: &ShellController) -> bool;
        fn installer_step(self: &ShellController) -> InstallerStep;
        /// The focused row or button of the step, from top to bottom; -1
        /// without one.
        fn installer_focus(self: &ShellController) -> i32;
        /// The disks to install on: `{ model, size }`, the model empty when it
        /// is unknown and the size in bytes.
        fn installer_disks(self: &ShellController) -> QList_QVariant;
        /// The place in `installerDisks` of the disk to install on, or -1.
        fn installer_chosen(self: &ShellController) -> i32;
        /// How much of the system is copied, from 0 to 100.
        fn installer_percent(self: &ShellController) -> i32;
        /// Whether the battery is too low to start an installation.
        fn installation_needs_charger(self: &ShellController) -> bool;
        /// The languages of the interface, each in itself.
        fn languages(self: &ShellController) -> QStringList;
        /// The one of `languages` in use.
        fn language_index(self: &ShellController) -> i32;
        /// The connected controllers in the order of their players, each `{ player:
        /// int, name: string, connection: ControllerConnection, responds: bool }`:
        /// `responds` once it was checked in the first boot.
        fn controllers(self: &ShellController) -> QList_QVariant;
        /// The id of the time zone; empty until it is known.
        fn time_zone(self: &ShellController) -> QString;
        /// Whether the network's time sets the clock, and the player does not.
        fn network_sets_clock(self: &ShellController) -> bool;
        /// Whether the time shows in twelve hours.
        fn twelve_hour(self: &ShellController) -> bool;
        /// The regions of the time zones, as `ZoneRegion` values.
        fn zone_regions(self: &ShellController) -> QList_i32;
        /// The focused or open region of `zoneRegions`; -1 while they are closed.
        fn zone_region(self: &ShellController) -> i32;
        /// The cities of the open region, each `{ name: string, offset: int }`, in
        /// minutes from UTC.
        fn zone_cities(self: &ShellController) -> QList_QVariant;
        /// The focused city of `zoneCities`; -1 while they are closed.
        fn zone_city(self: &ShellController) -> i32;
        /// The city of `zoneCities` whose time zone is in use; -1 for none.
        fn zone_current_city(self: &ShellController) -> i32;
        /// The part of the date or the time being edited.
        fn edited_field(self: &ShellController) -> ClockField;
        /// The day, month, year, hour and minute being edited.
        fn edited_values(self: &ShellController) -> QList_i32;
        /// The city of a time zone, `{ name: string, offset: int }`, the offset
        /// that of a Julian day, in minutes from UTC.
        #[qinvokable]
        fn city_of(self: &ShellController, time_zone: &QString, day: i64) -> QMap_QString_QVariant;
        /// Whether the Settings screen shows, under quick access or not.
        fn settings_open(self: &ShellController) -> bool;
        fn game_extensions(self: &ShellController) -> QString;
        /// Whether the page "Add" or its list of transfers shows, under quick
        /// access or not.
        fn add_open(self: &ShellController) -> bool;
        /// Whether the list shows in place of the rows.
        fn transfers_open(self: &ShellController) -> bool;
        /// The rows of the page, as `AddRow`.
        fn add_rows(self: &ShellController) -> QList_i32;
        /// A position among these rows; -1 while the list shows.
        fn add_focus(self: &ShellController) -> i32;
        /// How many new games the USB drives hold; -1 while it is not known.
        fn add_new_games(self: &ShellController) -> i32;
        /// How many programs they bring, from recipes, that the console lacks.
        fn add_programs(self: &ShellController) -> i32;
        /// The transfers, each `{ title: string, games: int, cover: string, origin:
        /// string, drive: string, fromDrive: bool, state: TransferState, copied:
        /// real, total: real, remaining: int }`: `title` is empty for several
        /// games, `origin` for a drive, `drive` for one without a label, and
        /// `remaining` is in seconds, -1 while it is not known.
        fn transfers(self: &ShellController) -> QList_QVariant;
        /// A position among them; -1 while the list is closed.
        fn transfer_focus(self: &ShellController) -> i32;
        fn transfer_options_open(self: &ShellController) -> bool;
        /// The transfer whose options are open, or were last, as in `transfers`.
        fn option_transfer(self: &ShellController) -> QMap_QString_QVariant;
        /// The entries of its options, as `TransferOption`.
        fn transfer_options(self: &ShellController) -> QList_i32;
        /// A position among these entries.
        fn transfer_option_focus(self: &ShellController) -> i32;
        fn import_open(self: &ShellController) -> bool;
        fn import_step(self: &ShellController) -> ImportStep;
        fn import_drives(self: &ShellController) -> QList_QVariant;
        fn import_drive(self: &ShellController) -> QString;
        fn import_checked(self: &ShellController) -> i32;
        fn import_scan(self: &ShellController) -> i32;
        fn import_found(self: &ShellController) -> i32;
        fn import_new(self: &ShellController) -> i32;
        fn import_included(self: &ShellController) -> QList_bool;
        fn import_focus(self: &ShellController) -> i32;
        fn import_selected(self: &ShellController) -> i32;
        fn import_selected_bytes(self: &ShellController) -> f64;
        fn import_needed_bytes(self: &ShellController) -> f64;
        fn import_free_bytes(self: &ShellController) -> f64;
        fn import_fits(self: &ShellController) -> bool;
        fn import_games(self: &ShellController) -> i32;
        fn import_copying(self: &ShellController) -> i32;
        fn import_index(self: &ShellController) -> i32;
        fn import_copied_bytes(self: &ShellController) -> f64;
        fn import_total_bytes(self: &ShellController) -> f64;
        fn import_remaining_seconds(self: &ShellController) -> i32;
        fn imports_to_drive(self: &ShellController) -> bool;
        fn import_lost_drive(self: &ShellController) -> bool;
        fn import_imported(self: &ShellController) -> i32;
        /// The games of the console that changed, when nothing else was imported.
        fn import_updated(self: &ShellController) -> i32;
        fn import_already(self: &ShellController) -> i32;
        /// The games that joined the transfers to wait for the player.
        fn import_held(self: &ShellController) -> i32;
        fn import_failures(self: &ShellController) -> i32;
        fn import_first_line(self: &ShellController) -> i32;
        /// What the console has of the program of each recipe found on the drive, as
        /// `ProgramStanding`.
        fn import_programs(self: &ShellController) -> QList_i32;
        /// The game of the library that each game found goes into; -1 for a new game.
        fn import_goes_into(self: &ShellController) -> QList_i32;
        /// Whether the player may say which game the focused game found is for.
        fn found_may_go_into_a_game(self: &ShellController) -> bool;
        /// The game found that `destinations` is about.
        fn destination_find(self: &ShellController) -> i32;
        /// The games that it may go into, and -1 for a new one.
        fn destinations(self: &ShellController) -> QList_i32;
        fn destination_focus(self: &ShellController) -> i32;
        /// The recipe whose page is open, or was last: `{ title: string, app: bool,
        /// version: string, licence: string, build: ProgramBuild, builder: string,
        /// publishers: string, network: bool, drives: bool, playerName: bool, bytes:
        /// real, installed: bool, updates: bool, older: bool, refusal: NoticeKind,
        /// refusalName: string, said: string, choosing: string }`. `licence` is empty
        /// for several, `refusal` is -1 when the program can be installed, and
        /// `choosing` is the label of the file whose list is open.
        fn recipe(self: &ShellController) -> QMap_QString_QVariant;
        /// The files that the player supplies: `{ label: string, name: string,
        /// optional: bool, offered: bool }`. `name` is empty until one is chosen, and
        /// `offered` tells whether there is any to choose.
        fn recipe_files(self: &ShellController) -> QList_QVariant;
        /// What can be supplied for the file whose list is open: `{ name: string, from:
        /// SupplyFrom, game: string, checked: bool }`.
        fn recipe_supplies(self: &ShellController) -> QList_QVariant;
        /// On the page 0 for the button and then the files, or a position in the list
        /// that is open.
        fn recipe_focus(self: &ShellController) -> i32;
        /// The profiles, oldest first, each `{ number: int, name: string, avatar:
        /// string }`: `number` is that of a default name, 0 for a `name` the
        /// player chose; `avatar` names its picture, for `avatarSource`, and is
        /// empty without one.
        fn profiles(self: &ShellController) -> QList_QVariant;
        /// The current one's place in `profiles`.
        fn current_profile(self: &ShellController) -> i32;
        /// Whether the Profiles screen shows, under quick access or not.
        fn profiles_open(self: &ShellController) -> bool;
        fn profiles_place(self: &ShellController) -> ProfilesPlace;
        /// The focused tile: a place in `profiles`, or their number for "Add a
        /// profile".
        fn profile_focus(self: &ShellController) -> i32;
        /// The profile whose tile shows the spinner, while the change to it
        /// waits for a game to end; -1 for none.
        fn profile_spinner(self: &ShellController) -> i32;
        /// Whether the row of profiles ends with "Add a profile".
        fn add_profile_tile(self: &ShellController) -> bool;
        /// The profile that the page, the pictures or the dialog is about, as in
        /// `profiles`; it stands while they fade out.
        fn chosen_profile(self: &ShellController) -> QMap_QString_QVariant;
        /// The rows of its page, as `ProfileRow` values.
        fn profile_rows(self: &ShellController) -> QList_i32;
        /// The focused row of `profileRows`.
        fn profile_row_focus(self: &ShellController) -> i32;
        /// The tabs of the pictures, by the names of their collections.
        fn avatar_tabs(self: &ShellController) -> QStringList;
        /// The one that shows: a place in `avatarTabs`.
        fn avatar_tab(self: &ShellController) -> i32;
        /// The focused picture: a place in the pictures of `avatarTab`.
        fn avatar_focus(self: &ShellController) -> i32;
        /// The name of the picture that has the mark, the one the profile has or
        /// the one chosen for a new profile; empty for none.
        fn avatar_marked(self: &ShellController) -> QString;
        /// The profile focused in "Who's playing?", kept under the switch dialog
        /// and quick access; -1 while it is closed.
        fn who_plays_focus(self: &ShellController) -> i32;
        /// The profile marked there: the one chosen that waits to become the
        /// current one, otherwise the current one.
        fn who_plays_marked(self: &ShellController) -> i32;
        /// Where the focus is on the Settings screen.
        fn settings_place(self: &ShellController) -> SettingsPlace;
        fn update_step(self: &ShellController) -> UpdateStep;
        /// The version offered, being applied or ready.
        fn update_version(self: &ShellController) -> QString;
        /// How far the update is; -1 unless it is being applied.
        fn update_percent(self: &ShellController) -> i32;
        /// Whether the battery is too low to start an update.
        fn update_needs_charger(self: &ShellController) -> bool;
        /// Whether the only update there is, on a drive, is damaged.
        fn update_damaged(self: &ShellController) -> bool;
        /// Whether the update offered or being applied comes from the network.
        fn update_online(self: &ShellController) -> bool;
        fn update_search(self: &ShellController) -> UpdateSearch;
        fn update_end(self: &ShellController) -> UpdateEnd;
        /// The section whose rows show.
        fn settings_section(self: &ShellController) -> SettingsSection;
        /// The rows of that section, as `SettingsRow` values.
        fn settings_rows(self: &ShellController) -> QList_i32;
        /// The row of `settingsRows` that has the focus, or takes it when the
        /// focus enters the rows; -1 for none.
        fn settings_focus(self: &ShellController) -> i32;
        /// The focused row of the page that shows, one of `languages` or a
        /// `ClockRow`, that of the connection or the one that forgets of a
        /// network, or button of a stage, from 0; -1 on a page without any and
        /// off the pages.
        fn settings_page_focus(self: &ShellController) -> i32;
        /// The "Interface size" setting.
        fn interface_size(self: &ShellController) -> InterfaceSize;
        /// Its factor, the `uiScale` of every window's `Metrics`.
        fn ui_scale(self: &ShellController) -> f64;
        /// The "Screen off after" setting, in minutes; 0 for never.
        fn screen_off_minutes(self: &ShellController) -> i32;
        /// How long before the console sleeps while its own screen shows the
        /// picture, in minutes; 0 for never.
        fn sleep_minutes(self: &ShellController) -> i32;
        /// The same, while an external display shows it.
        fn sleep_on_tv_minutes(self: &ShellController) -> i32;
        /// How games' pixels are drawn.
        fn picture(self: &ShellController) -> Picture;
        /// What fills the screen around a game's picture.
        fn surround(self: &ShellController) -> Surround;
        /// Whether a game's picture is stretched to the whole screen.
        fn fill_screen(self: &ShellController) -> bool;
        /// What text entry asks for, or asked for last once it is closed.
        fn text_subject(self: &ShellController) -> TextSubject;
        /// Which button confirms, as the player chose it.
        fn confirm_choice(self: &ShellController) -> ConfirmChoice;
        /// Where a console's buttons are on the player's controller.
        fn buttons_in_games(self: &ShellController) -> ButtonLayout;
        /// Whether the interface has sounds.
        fn interface_sounds(self: &ShellController) -> bool;
        /// What players call the arrangement of the on-screen keyboard.
        fn keyboard_layout(self: &ShellController) -> QString;
        /// Whether games may make controllers vibrate.
        fn vibration(self: &ShellController) -> bool;
        /// Whether the interface fades where it would move.
        fn reduced_motion(self: &ShellController) -> bool;
        /// Whether the console looks for updates online by itself.
        fn look_for_updates(self: &ShellController) -> bool;
        /// The sections of the Settings screen, as `SettingsSection` values.
        fn settings_sections(self: &ShellController) -> QList_i32;
        /// Whether the wired connection is on.
        fn wired_on(self: &ShellController) -> bool;
        /// Whether a cable connects the console.
        fn wired_connected(self: &ShellController) -> bool;
        fn wifi_on(self: &ShellController) -> bool;
        /// Whether a switch of the device keeps Wi-Fi off.
        fn wifi_blocked(self: &ShellController) -> bool;
        /// Whether the console is connected by Wi-Fi.
        fn wifi_connected(self: &ShellController) -> bool;
        /// The networks of the rows, in their order, as maps: `name`,
        /// `signal` from 1 to 3 (0 out of range), `standing` (a
        /// `NetworkStanding`), `known` and `secured`.
        fn networks(self: &ShellController) -> QList_QVariant;
        fn network_search(self: &ShellController) -> NetworkSearch;
        /// The name of the network that the player joins, or joined last.
        fn joined_network(self: &ShellController) -> QString;
        /// Whether the join under way still looks for the name typed.
        fn looks_for_name(self: &ShellController) -> bool;
        /// Why the join failed.
        fn join_error(self: &ShellController) -> JoinError;
        /// What the games on the console take, in bytes.
        fn storage_games_size(self: &ShellController) -> f64;
        /// The games on the console, the largest first.
        fn storage_games(self: &ShellController) -> QList_i32;
        /// What the saves take, what the rest does, what is free, and the size of
        /// the storage, in bytes; -1 until it is measured.
        fn storage_saves(self: &ShellController) -> f64;
        fn storage_other(self: &ShellController) -> f64;
        fn storage_free(self: &ShellController) -> f64;
        fn storage_total(self: &ShellController) -> f64;
        fn storage_room(self: &ShellController) -> StorageRoom;
        /// The saves of the games that are not on the console, as maps: `title`,
        /// empty when it is lost, `size` and `profile`, as in `profiles`.
        fn kept_saves(self: &ShellController) -> QList_QVariant;
        /// The one that `DeleteSaveDialog` is about; it stands while that fades
        /// out.
        fn asked_save(self: &ShellController) -> QMap_QString_QVariant;
        /// The games whose drive is not connected.
        fn away_games(self: &ShellController) -> QList_i32;
        /// The drives that keep games, as maps: `name`, empty when it is not known,
        /// `size`, `connected`, `damaged`, `free`, -1 until it is known, `action`, a
        /// `DriveAction`, and `games`, the largest first.
        fn games_drives(self: &ShellController) -> QList_QVariant;
        /// The one whose page shows, which stands while that fades out; -1 for none.
        fn page_drive(self: &ShellController) -> i32;
        /// The one that new games go to; -1 for the console.
        fn new_games_drive(self: &ShellController) -> i32;
        /// The disks that can be erased to keep games, as maps: `name` and `size`,
        /// as for the drives, `preparing`, and `foreign`, whether it holds games that the
        /// console does not know.
        fn disks(self: &ShellController) -> QList_QVariant;
        /// The one that `PrepareDriveDialog` is about; it stands while that fades
        /// out.
        fn asked_disk(self: &ShellController) -> QMap_QString_QVariant;
        /// `name` and `size` of the drive that `ForgetDriveDialog` is about, which
        /// stands likewise.
        fn forgotten_drive(self: &ShellController) -> QMap_QString_QVariant;
        fn airplane_mode(self: &ShellController) -> bool;
        /// Whether Bluetooth is to be on, which only airplane mode changes.
        fn bluetooth_on(self: &ShellController) -> bool;
        /// Whether the player acts through Bluetooth, which stays on then.
        fn bluetooth_needed(self: &ShellController) -> bool;
        /// The controllers and keyboards paired, in the order of their rows,
        /// as maps: `name`, `kind` (a `DeviceKind`), `connected`, and `player`,
        /// the number of a controller that plays, or 0.
        fn devices(self: &ShellController) -> QList_QVariant;
        /// The headphones and speakers paired, likewise.
        fn headphones(self: &ShellController) -> QList_QVariant;
        /// The devices in pairing mode, as maps: `name`, `kind` (a
        /// `DeviceKind`) and `state` (a `FoundState`).
        fn found_devices(self: &ShellController) -> QList_QVariant;
        /// The place in it of the focused one; -1 for none.
        fn found_focus(self: &ShellController) -> i32;
        fn pairing_hint(self: &ShellController) -> PairingHint;
        /// The name of the device whose pairing asks for a code, and the code.
        fn coded_device(self: &ShellController) -> QString;
        fn pairing_code(self: &ShellController) -> QString;
        /// The controllers connected otherwise than as a paired device, in the
        /// order of their rows, as maps: `player`, `name`, `battery` in
        /// percent, or -1, and `labels` (a `ButtonLabels`).
        fn unpaired_controllers(self: &ShellController) -> QList_QVariant;
        /// `ControllerPageRow` values, those of the page of the focused
        /// controller or device.
        fn controller_page_rows(self: &ShellController) -> QList_i32;
        /// The controller of the focused row, or that its device is, as one of
        /// them; empty for none.
        fn focused_controller(self: &ShellController) -> QMap_QString_QVariant;
        /// The game to close before a controller can be tested or that game
        /// removed, -1 without one, and whether it is closing.
        fn blocker(self: &ShellController) -> i32;
        fn blocker_closes(self: &ShellController) -> bool;
        /// How many numbers the order being chosen gives; 0 while none is.
        fn player_order_length(self: &ShellController) -> i32;
        /// The names of the controllers that took the first ones.
        fn player_order(self: &ShellController) -> QStringList;
        /// The buttons that the controller tested holds, as
        /// `ControllerButton` values.
        fn test_held(self: &ShellController) -> QList_i32;
        /// In percent: the left stick across, positive to the right, and up,
        /// then the right one, L2 and R2.
        fn test_axes(self: &ShellController) -> QList_i32;
        /// The version of the system; empty when unknown.
        fn console_version(self: &ShellController) -> QString;
        /// The processor's name; empty when unknown.
        fn processor(self: &ShellController) -> QString;
        /// The memory as sold; 0 when unknown.
        fn memory_gb(self: &ShellController) -> i32;
        /// Text entry over home, and whether it is open.
        fn text_entry(self: &ShellController) -> *mut TextEntryView;
        /// The keyboard over a program, and whether it is open.
        fn program_keyboard(self: &ShellController) -> *mut TextEntryView;
        /// Whether it is at the top of the screen.
        fn program_keyboard_at_top(self: &ShellController) -> bool;

        #[qsignal]
        fn program_keyboard_at_top_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn screen_changed(self: Pin<&mut ShellController>);
        /// `locale` and `translation` changed.
        #[qsignal]
        fn language_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn library_open_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn recent_games_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn recent_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn recent_slots_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn library_tile_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn library_games_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn library_apps_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn library_tabs_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn library_tab_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn library_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn library_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn suspended_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn session_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn session_installer_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn save_error_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn launched_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn spinner_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn launch_cancellable_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn home_dialog_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn home_dialog_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn menu_dialog_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn menu_dialog_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn dialog_target_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn options_open_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn details_open_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn options_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn option_entries_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn option_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn option_title_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn additions_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn buttons_page_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn menu_over_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn menu_entries_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn menu_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn discs_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn request_pending_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn writing_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn power_rows_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn power_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn critical_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn system_layer_open_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn critical_in_front_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn critical_seconds_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn critical_request_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn critical_over_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn lost_dialog_open_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn lost_dialog_over_power_menu_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn lost_players_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn layers_over_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn volume_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn muted_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn battery_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn brightness_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn session_seconds_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn played_seconds_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn screen_choice_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn display_mode_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn notices_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn indicator_level_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn indicator_percent_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn indicator_muted_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn indicator_shown_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn players_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn no_controller_open_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn touch_dismisses_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn touch_acts_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn focus_hidden_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn controller_prompt_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn prompted_controller_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn button_labels_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn confirms_right_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn text_subject_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn confirm_choice_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn system_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn first_boot_open_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn first_boot_step_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn first_boot_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn first_boot_games_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn first_boot_help_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn installer_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn controllers_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn time_zone_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn network_sets_clock_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn twelve_hour_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn zone_regions_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn zone_region_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn zone_cities_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn zone_city_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn zone_current_city_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn edited_field_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn edited_values_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn settings_open_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn add_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn import_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn profiles_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn settings_place_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn update_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn settings_section_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn settings_rows_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn settings_sections_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn devices_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn connected_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn test_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn storage_changed(self: Pin<&mut ShellController>);

        #[qsignal]
        fn drives_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn network_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn settings_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn settings_page_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn interface_size_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn ui_scale_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn screen_off_minutes_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn sleep_minutes_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn sleep_on_tv_minutes_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn picture_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn surround_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn fill_screen_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn buttons_in_games_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn interface_sounds_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn keyboard_layout_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn vibration_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn reduced_motion_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn look_for_updates_changed(self: Pin<&mut ShellController>);

        /// The focused element was pressed and acts. Comes before the change
        /// it makes, while the element still has the focus.
        #[qsignal]
        fn element_pressed(self: Pin<&mut ShellController>);
        /// `Effect::Boundary`.
        #[qsignal]
        fn boundary_reached(self: Pin<&mut ShellController>, direction: Direction);
        /// `Effect::LevelBoundary`.
        #[qsignal]
        fn level_boundary_reached(self: Pin<&mut ShellController>, direction: Direction);
        /// `Effect::ShowHome`.
        #[qsignal]
        fn home_requested(self: Pin<&mut ShellController>);
        /// `Effect::ShowGame`.
        #[qsignal]
        fn game_requested(self: Pin<&mut ShellController>, instance: &QString);
        /// `Effect::MapMenu` (true) and `Effect::UnmapMenu` (false).
        #[qsignal]
        fn menu_requested(self: Pin<&mut ShellController>, mapped: bool);
        /// `Effect::MapNoController` (true) and `Effect::UnmapNoController`
        /// (false).
        #[qsignal]
        fn no_controller_requested(self: Pin<&mut ShellController>, mapped: bool);
        /// `Effect::MapKeyboard` (true) and `Effect::UnmapKeyboard` (false).
        #[qsignal]
        fn keyboard_requested(self: Pin<&mut ShellController>, mapped: bool);
        /// A press of `Effect::Type`: the key of `keymap` that does it, by its
        /// evdev code, and the character it types, if any.
        #[qsignal]
        fn typed(self: Pin<&mut ShellController>, character: &QString, code: u32, shift: bool);
        /// `Effect::MapNotices` (true) and `Effect::UnmapNotices` (false).
        #[qsignal]
        fn notices_requested(self: Pin<&mut ShellController>, mapped: bool);
        /// `Effect::ConfigureDisplays`.
        #[qsignal]
        fn displays_requested(
            self: Pin<&mut ShellController>,
            serial: u32,
            enabled: &QList_u32,
            primary: u32,
        );
        /// `Effect::LightDisplay`.
        #[qsignal]
        fn light_requested(
            self: Pin<&mut ShellController>,
            display: u32,
            light: DisplayLight,
            undimmed: bool,
        );
        /// What games see for each button of the controllers with `labels`
        /// changed: `GameButton` values, one per button.
        #[qsignal]
        fn game_buttons_requested(
            self: Pin<&mut ShellController>,
            labels: ButtonLabels,
            buttons: &QList_u32,
        );
        /// `Effect::StopVibration`.
        #[qsignal]
        fn vibration_stop_requested(self: Pin<&mut ShellController>);
        /// `Effect::StartTest`.
        #[qsignal]
        fn test_requested(self: Pin<&mut ShellController>, controller: u32);
        /// `Effect::StopTest`.
        #[qsignal]
        fn test_over(self: Pin<&mut ShellController>);
        /// `Effect::SetPlayerOrder`.
        #[qsignal]
        fn player_order_requested(self: Pin<&mut ShellController>, controllers: &QList_u32);
        /// The next `Input::Tick` is due in `delay_ms`.
        #[qsignal]
        fn tick_scheduled(self: Pin<&mut ShellController>, delay_ms: i32);
        /// No `Input::Tick` is due.
        #[qsignal]
        fn tick_cancelled(self: Pin<&mut ShellController>);
        /// `Effect::LoadScreens`.
        #[qsignal]
        fn library_opened(self: Pin<&mut ShellController>);
        /// The library cannot be opened: the shell has nothing to offer.
        #[qsignal]
        fn start_failed(self: Pin<&mut ShellController>);

        /// The title of the game of this index.
        #[qinvokable]
        fn title_name(self: &ShellController, game: i32) -> QString;
        /// Whether the game of this index is an app, which has words of its own.
        #[qinvokable]
        fn title_is_app(self: &ShellController, game: i32) -> bool;
        /// The bytes that the game of this index takes.
        #[qinvokable]
        fn title_size(self: &ShellController, game: i32) -> f64;
        /// The cover of the game of this index, a local file; empty for a
        /// game without one.
        #[qinvokable]
        fn title_cover(self: &ShellController, game: i32) -> QUrl;
        /// The names of the pictures of a tab, in the order they show.
        #[qinvokable]
        fn avatars_of(self: &ShellController, tab: i32) -> QStringList;
        /// The file of the picture of this name; empty for a name that this
        /// version does not know.
        #[qinvokable]
        fn avatar_source(self: &ShellController, name: &QString) -> QUrl;
        /// The number of columns the view lays out in the library grid.
        #[qinvokable]
        fn set_library_columns(self: Pin<&mut ShellController>, columns: i32);
        /// The number of columns the view lays out in the grid of pictures.
        #[qinvokable]
        fn set_avatar_columns(self: Pin<&mut ShellController>, columns: i32);
        /// How the view words the name of a player who chose none, `%1` its
        /// number.
        #[qinvokable]
        fn set_default_name(self: Pin<&mut ShellController>, wording: &QString);
        /// The title of a game found on the drive.
        #[qinvokable]
        fn found_title(self: &ShellController, found: i32) -> QString;
        /// The bytes of a game found on the drive.
        #[qinvokable]
        fn found_bytes(self: &ShellController, found: i32) -> f64;
        /// Whether a game found on the drive is on the console already.
        #[qinvokable]
        fn found_on_console(self: &ShellController, found: i32) -> bool;
        /// Whether the console runs a game found on the drive, as far as is known.
        #[qinvokable]
        fn found_runs(self: &ShellController, found: i32) -> bool;
        /// The address of the cover of a game found on the drive; empty
        /// without one.
        #[qinvokable]
        fn found_cover(self: &ShellController, found: i32) -> QString;
        /// The title of the program of a recipe found on the drive.
        #[qinvokable]
        fn program_title(self: &ShellController, found: i32) -> QString;
        /// The bytes of its downloads.
        #[qinvokable]
        fn program_bytes(self: &ShellController, found: i32) -> f64;
        /// The address of its cover; empty without one.
        #[qinvokable]
        fn program_cover(self: &ShellController, found: i32) -> QString;
        /// The name of a file that was not imported.
        #[qinvokable]
        fn failure_name(self: &ShellController, failure: i32) -> QString;
        /// For a game in an archive, its name there.
        #[qinvokable]
        fn failure_entry(self: &ShellController, failure: i32) -> QString;
        #[qinvokable]
        fn failure_reason(self: &ShellController, failure: i32) -> ImportFailure;
        /// The title of the game that it was for; empty for a game of its own.
        #[qinvokable]
        fn failure_game(self: &ShellController, failure: i32) -> QString;
        /// The number of lines the view shows at once of what was added to a game.
        #[qinvokable]
        fn set_addition_lines(self: Pin<&mut ShellController>, lines: i32);
        /// The number of lines the view shows at once of the files that were
        /// not imported.
        #[qinvokable]
        fn set_import_lines(self: Pin<&mut ShellController>, lines: i32);

        /// The first screen is loaded, and can show.
        fn screen_ready(self: Pin<&mut ShellController>);
        /// The boot scene covers the primary output, now that the console
        /// restarts or powers off.
        fn scene_shown(self: Pin<&mut ShellController>);
        /// A finger on the on-screen keyboard, whose sides are 0 and 1.
        #[qinvokable]
        fn touch_keyboard(
            self: Pin<&mut ShellController>,
            finger: i32,
            phase: TouchPhase,
            x: f64,
            y: f64,
        );
        /// A finger on the field of text entry: `position` counts UTF-16
        /// units of the text shown.
        #[qinvokable]
        fn place_text_caret(self: Pin<&mut ShellController>, position: i32);
        /// A finger on the Cancel button of text entry.
        #[qinvokable]
        fn cancel_text(self: Pin<&mut ShellController>);
        /// The first finger down on home, or on a layer over it, landed;
        /// `finger` is the id of its point.
        #[qinvokable]
        fn touch_landed(self: Pin<&mut ShellController>, finger: i32);
        /// It moved further than a tap does.
        #[qinvokable]
        fn touch_moved(self: Pin<&mut ShellController>, finger: i32);
        /// It tapped the element at `index` of `list`.
        #[qinvokable]
        fn touch_tapped(
            self: Pin<&mut ShellController>,
            finger: i32,
            list: TouchedList,
            index: i32,
        );
        /// It tapped the hint of B.
        #[qinvokable]
        fn touch_back(self: Pin<&mut ShellController>, finger: i32);
        /// It tapped the no-controller layer.
        #[qinvokable]
        fn touch_dismissed(self: Pin<&mut ShellController>, finger: i32);
        /// It scrolls the row or the grid of home, or that one stopped.
        #[qinvokable]
        fn touch_scrolled(self: Pin<&mut ShellController>, list: TouchedList, shows_focus: bool);
        /// The locale of the interface's language, such as "en_GB".
        fn locale(self: &ShellController) -> QString;
        /// The translation into it, which lives as long as the process.
        fn translation(self: &ShellController) -> &[u8];
        /// Once, on the first frame of the first screen.
        fn started(self: &ShellController);

        /// `hearth_shell_v1.action`.
        fn action(self: Pin<&mut ShellController>, action: ShellAction, pressed: bool, time: u32);
        /// An action of the controller `id`.
        #[cxx_name = "controllerAction"]
        fn controller_action(
            self: Pin<&mut ShellController>,
            id: u32,
            action: ShellAction,
            pressed: bool,
            time: u32,
        );
        /// A key of a keyboard, without auto-repeat, and the text it types.
        fn key(self: Pin<&mut ShellController>, key: Key, text: &QString, pressed: bool, time: u32);
        /// `hearth_shell_v1.system_key`.
        fn system_key(self: Pin<&mut ShellController>, key: SystemKey, pressed: bool, time: u32);
        /// `hearth_shell_v1.foreground`.
        fn foreground(self: Pin<&mut ShellController>, instance: &QString);
        /// `hearth_shell_v1.button_labels`.
        fn set_button_labels(self: Pin<&mut ShellController>, labels: ButtonLabels);
        /// `hearth_shell_v1.confirm_button`.
        fn set_confirms_right(self: Pin<&mut ShellController>, right: bool);
        /// `ext_idle_notification_v1`, of input alone.
        fn input_idle(self: Pin<&mut ShellController>, idle: bool);
        /// `zwp_input_method_v2.activate` (true) and `deactivate` (false).
        fn program_field(self: Pin<&mut ShellController>, enabled: bool);
        /// The keymap of the keys of `typed`, in the text format of XKB.
        fn keymap(self: &ShellController) -> QString;
        /// `hearth_shell_v1.app_plays`.
        fn app_plays(self: Pin<&mut ShellController>, plays: bool);
        /// `hearth_shell_v1.game_mapped`.
        fn game_mapped(self: Pin<&mut ShellController>, instance: &QString);
        /// `hearth_shell_v1.game_gone`.
        fn game_gone(self: Pin<&mut ShellController>, instance: &QString);
        /// `hearth_shell_v1.controller`.
        fn controller_connected(self: Pin<&mut ShellController>, id: u32);
        /// `hearth_controller_v1.name`.
        fn controller_named(self: Pin<&mut ShellController>, id: u32, name: &QString);
        /// `hearth_controller_v1.connection`.
        fn controller_connection(
            self: Pin<&mut ShellController>,
            id: u32,
            connection: ControllerConnection,
        );
        /// `hearth_controller_v1.device`.
        fn controller_device(self: Pin<&mut ShellController>, id: u32, syspath: &QString);
        /// `hearth_controller_v1.button_labels`.
        fn controller_labels(self: Pin<&mut ShellController>, id: u32, labels: ButtonLabels);
        /// The events of a `hearth_controller_input_v1`.
        fn test_confirms_right(self: Pin<&mut ShellController>, right: bool);
        fn test_button(self: Pin<&mut ShellController>, button: RawButton, pressed: bool);
        fn test_axis(self: Pin<&mut ShellController>, axis: RawAxis, value: f64);
        fn test_ended(self: Pin<&mut ShellController>);
        /// `hearth_controller_v1.active`.
        fn controller_active(self: Pin<&mut ShellController>, id: u32);
        /// `hearth_controller_v1.player`.
        fn controller_player(self: Pin<&mut ShellController>, id: u32, number: u32);
        /// `hearth_controller_v1.removed`.
        fn controller_removed(self: Pin<&mut ShellController>, id: u32);
        /// `hearth_shell_v1.controllers_interrupted`.
        fn controllers_interrupted(self: Pin<&mut ShellController>);
        /// `hearth_shell_v1.controllers_done`.
        fn controllers_done(self: Pin<&mut ShellController>);
        /// `hearth_shell_v1.keyboard`.
        fn keyboard_connected(self: Pin<&mut ShellController>, id: u32, syspath: &QString);
        /// `hearth_shell_v1.keyboard_removed`.
        fn keyboard_removed(self: Pin<&mut ShellController>, id: u32);
        /// `hearth_shell_v1.primary_touch`.
        fn primary_touch(self: Pin<&mut ShellController>, present: bool);
        /// `hearth_shell_v1.display`, with the events of its object.
        fn display_connected(self: Pin<&mut ShellController>, display: &DisplayInfo);
        /// `hearth_display_v1.removed`.
        fn display_removed(self: Pin<&mut ShellController>, id: u32);
        /// `hearth_shell_v1.output_configuration`; `primary` is 0 for none.
        fn displays_configured(
            self: Pin<&mut ShellController>,
            serial: u32,
            enabled: &QList_u32,
            primary: u32,
        );
        /// The time announced by `tick_scheduled` has come.
        fn tick(self: Pin<&mut ShellController>);

        #[cxx_override]
        #[rust_name = "row_count"]
        fn rowCount(self: &ShellController, parent: &QModelIndex) -> i32;
        #[cxx_override]
        fn data(self: &ShellController, index: &QModelIndex, role: i32) -> QVariant;
        #[cxx_override]
        #[rust_name = "role_names"]
        fn roleNames(self: &ShellController) -> QHash_i32_QByteArray;

        #[inherit]
        fn begin_insert_rows(
            self: Pin<&mut ShellController>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );
        #[inherit]
        fn end_insert_rows(self: Pin<&mut ShellController>);
        #[inherit]
        fn begin_remove_rows(
            self: Pin<&mut ShellController>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );
        #[inherit]
        fn end_remove_rows(self: Pin<&mut ShellController>);
        #[inherit]
        fn index(
            self: &ShellController,
            row: i32,
            column: i32,
            parent: &QModelIndex,
        ) -> QModelIndex;
        #[inherit]
        #[qsignal]
        fn data_changed(
            self: Pin<&mut ShellController>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QList_i32,
        );
    }

    impl cxx_qt::Constructor<(ShellSetup,), NewArguments = (ShellSetup,)> for ShellController {}

    impl cxx_qt::Threading for ShellController {}
}

pub use ffi::{ShellController, ShellSetup};
