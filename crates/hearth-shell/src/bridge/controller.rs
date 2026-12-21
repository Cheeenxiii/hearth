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
        type QList_QVariant = cxx_qt_lib::QList<cxx_qt_lib::QVariant>;
    }

    // SAFETY: the shared enums of the input bridge, declared with its header.
    #[namespace = "hearth"]
    unsafe extern "C++" {
        include!("hearth-shell/src/bridge/input.cxx.h");
        type ShellAction = crate::bridge::input::ShellAction;
        type SystemKey = crate::bridge::input::SystemKey;
        #[namespace = "Qt"]
        type Key = crate::bridge::input::Key;
    }

    // SAFETY: the factory is defined in cpp/shell_host.cpp with this
    // signature; it only constructs the object.
    #[namespace = "hearth"]
    unsafe extern "C++" {
        include!("hearth-shell/cpp/controller_factory.h");
        #[rust_name = "new_shell_controller"]
        fn newShellController(setup: ShellSetup) -> UniquePtr<ShellController>;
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
        Home,
        Launching,
        Playing,
        HomeMenu,
    }

    /// The entries of the HOME menu.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum MenuEntry {
        Resume,
        ReturnHome,
        CloseGame,
    }

    /// The buttons of home's system row.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum SystemButton {
        LibraryButton,
    }

    /// A confirm dialog, over home or over the HOME menu.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum Dialog {
        NoDialog,
        SwitchDialog,
        CloseDialog,
    }

    /// What a notice says about its game.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum NoticeKind {
        Crashed,
        DisplayLost,
        SaveFailed,
        ContentUnreadable,
        DisplayFailed,
        StartFailed,
        Unresponsive,
        CloseFailed,
        SleepFailed,
    }

    /// `hearth_shell_v1.button_labels`: the labels printed on the face
    /// buttons of the controller last used. The C++ side asserts that the
    /// values match the protocol's.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum ButtonLabels {
        Position,
        Xbox,
        PlayStation,
        Nintendo,
    }

    /// The direction of a move that reached an edge; `InPlace` for a press
    /// with nothing to do.
    #[qenum]
    #[namespace = "hearth::Shell"]
    enum Direction {
        Up,
        Down,
        Left,
        Right,
        InPlace,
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
        #[qproperty(bool, system_row_focused, READ = system_row_focused, NOTIFY = system_row_focused_changed)]
        #[qproperty(QList_i32, system_buttons, READ = system_buttons, CONSTANT)]
        #[qproperty(i32, system_focus, READ = system_focus, NOTIFY = system_focus_changed)]
        #[qproperty(i32, library_focus, READ = library_focus, NOTIFY = library_focus_changed)]
        #[qproperty(i32, suspended_game, READ = suspended_game, NOTIFY = suspended_game_changed)]
        #[qproperty(i32, session_game, READ = session_game, NOTIFY = session_game_changed)]
        #[qproperty(i32, spinner_game, READ = spinner_game, NOTIFY = spinner_game_changed)]
        #[qproperty(Dialog, home_dialog, READ = home_dialog, NOTIFY = home_dialog_changed)]
        #[qproperty(i32, home_dialog_focus, READ = home_dialog_focus, NOTIFY = home_dialog_focus_changed)]
        #[qproperty(Dialog, menu_dialog, READ = menu_dialog, NOTIFY = menu_dialog_changed)]
        #[qproperty(i32, menu_dialog_focus, READ = menu_dialog_focus, NOTIFY = menu_dialog_focus_changed)]
        #[qproperty(i32, dialog_target, READ = dialog_target, NOTIFY = dialog_target_changed)]
        #[qproperty(bool, menu_over_game, READ = menu_over_game, NOTIFY = menu_over_game_changed)]
        #[qproperty(QList_i32, menu_entries, READ = menu_entries, NOTIFY = menu_entries_changed)]
        #[qproperty(i32, menu_focus, READ = menu_focus, NOTIFY = menu_focus_changed)]
        #[qproperty(QList_QVariant, notices, READ = notices, NOTIFY = notices_changed)]
        #[qproperty(QList_i32, players, READ = players, NOTIFY = players_changed)]
        #[qproperty(ButtonLabels, button_labels, READ = button_labels, NOTIFY = button_labels_changed)]
        #[qproperty(f64, ui_scale, READ = ui_scale, CONSTANT)]
        type ShellController = super::ShellControllerRust;

        fn screen(self: &ShellController) -> Screen;
        /// Whether home shows the library grid rather than the recent row.
        fn library_open(self: &ShellController) -> bool;
        /// The games of the recent row, as library rows; the Library tile
        /// follows them.
        fn recent_games(self: &ShellController) -> QList_i32;
        /// A position in the recent row; `recentGames.length` is the
        /// Library tile.
        fn recent_focus(self: &ShellController) -> i32;
        /// Whether the system row has the focus rather than the recent row.
        fn system_row_focused(self: &ShellController) -> bool;
        /// The buttons of the system row, as `SystemButton` values.
        fn system_buttons(self: &ShellController) -> QList_i32;
        /// A position in `systemButtons`.
        fn system_focus(self: &ShellController) -> i32;
        fn library_focus(self: &ShellController) -> i32;
        /// The game A resumes; -1 for none.
        fn suspended_game(self: &ShellController) -> i32;
        /// The game whose unit is alive, whatever it does; -1 for none.
        fn session_game(self: &ShellController) -> i32;
        /// The game whose tile shows the spinner; -1 for none.
        fn spinner_game(self: &ShellController) -> i32;
        /// The dialog over home, kept under the HOME menu.
        fn home_dialog(self: &ShellController) -> Dialog;
        /// 0 for the safe button, 1 for the other.
        fn home_dialog_focus(self: &ShellController) -> i32;
        /// The dialog over the HOME menu.
        fn menu_dialog(self: &ShellController) -> Dialog;
        /// 0 for the safe button, 1 for the other.
        fn menu_dialog_focus(self: &ShellController) -> i32;
        /// The game a switch dialog would start; -1 for none.
        fn dialog_target(self: &ShellController) -> i32;
        /// Whether the HOME menu shows over the paused game, which closing
        /// it resumes.
        fn menu_over_game(self: &ShellController) -> bool;
        /// The entries the HOME menu shows, as `MenuEntry` values.
        fn menu_entries(self: &ShellController) -> QList_i32;
        /// The focused entry of `menuEntries`; -1 for none.
        fn menu_focus(self: &ShellController) -> i32;
        /// Newest first, each `{ kind: NoticeKind, game: row }`; `game` is
        /// -1 for a notice about the console, and identifies the notice.
        fn notices(self: &ShellController) -> QList_QVariant;
        /// The player numbers of the connected controllers, in order.
        fn players(self: &ShellController) -> QList_i32;
        fn button_labels(self: &ShellController) -> ButtonLabels;
        /// The "Interface size" setting, the `uiScale` of every window's
        /// `Metrics`.
        fn ui_scale(self: &ShellController) -> f64;

        #[qsignal]
        fn screen_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn library_open_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn recent_games_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn recent_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn system_row_focused_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn system_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn library_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn suspended_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn session_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn spinner_game_changed(self: Pin<&mut ShellController>);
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
        fn menu_over_game_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn menu_entries_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn menu_focus_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn notices_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn players_changed(self: Pin<&mut ShellController>);
        #[qsignal]
        fn button_labels_changed(self: Pin<&mut ShellController>);

        /// `Effect::Boundary`.
        #[qsignal]
        fn boundary_reached(self: Pin<&mut ShellController>, direction: Direction);
        /// `Effect::ShowHome`.
        #[qsignal]
        fn home_requested(self: Pin<&mut ShellController>);
        /// `Effect::ShowGame`.
        #[qsignal]
        fn game_requested(self: Pin<&mut ShellController>, instance: &QString);
        /// `Effect::MapMenu` (true) and `Effect::UnmapMenu` (false).
        #[qsignal]
        fn menu_requested(self: Pin<&mut ShellController>, mapped: bool);
        /// `Effect::MapNotices` (true) and `Effect::UnmapNotices` (false).
        #[qsignal]
        fn notices_requested(self: Pin<&mut ShellController>, mapped: bool);
        /// The next `Input::Tick` is due in `delay_ms`.
        #[qsignal]
        fn tick_scheduled(self: Pin<&mut ShellController>, delay_ms: i32);
        /// No `Input::Tick` is due.
        #[qsignal]
        fn tick_cancelled(self: Pin<&mut ShellController>);

        /// The title of the game at a library row.
        #[qinvokable]
        fn title_name(self: &ShellController, row: i32) -> QString;
        /// The hue, in degrees, of the key colour of the game at a library
        /// row.
        #[qinvokable]
        fn title_hue(self: &ShellController, row: i32) -> i32;
        /// The cover of the game at a library row, a local file; empty for a
        /// game without one.
        #[qinvokable]
        fn title_cover(self: &ShellController, row: i32) -> QUrl;
        /// The number of columns the view lays out in the library grid.
        #[qinvokable]
        fn set_library_columns(self: Pin<&mut ShellController>, columns: i32);

        /// `hearth_shell_v1.action`.
        fn action(self: Pin<&mut ShellController>, action: ShellAction, pressed: bool, time: u32);
        /// A key of a keyboard, without auto-repeat.
        fn key(self: Pin<&mut ShellController>, key: Key, pressed: bool, time: u32);
        /// `hearth_shell_v1.system_key`.
        fn system_key(self: Pin<&mut ShellController>, key: SystemKey, pressed: bool, time: u32);
        /// `hearth_shell_v1.foreground`.
        fn foreground(self: Pin<&mut ShellController>, instance: &QString);
        /// `hearth_shell_v1.button_labels`.
        fn set_button_labels(self: Pin<&mut ShellController>, labels: ButtonLabels);
        /// `hearth_shell_v1.game_mapped`.
        fn game_mapped(self: Pin<&mut ShellController>, instance: &QString);
        /// `hearth_shell_v1.game_gone`.
        fn game_gone(self: Pin<&mut ShellController>, instance: &QString);
        /// `hearth_shell_v1.controller`.
        fn controller_connected(self: Pin<&mut ShellController>, id: u32);
        /// `hearth_controller_v1.player`.
        fn controller_player(self: Pin<&mut ShellController>, id: u32, number: u32);
        /// `hearth_controller_v1.removed`.
        fn controller_removed(self: Pin<&mut ShellController>, id: u32);
        /// `hearth_shell_v1.controllers_done`.
        fn controllers_done(self: Pin<&mut ShellController>);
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
    }

    impl cxx_qt::Constructor<(ShellSetup,), NewArguments = (ShellSetup,)> for ShellController {}

    impl cxx_qt::Threading for ShellController {}
}

pub use ffi::{ShellController, ShellSetup};
