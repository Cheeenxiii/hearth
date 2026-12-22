//! The `TextEntryView` QObject, implemented in `crate::text_view`.

use crate::text_view::TextEntryViewRust;

#[cxx_qt::bridge]
pub mod ffi {
    // SAFETY: types from cxx-qt-lib, declared with the headers that define
    // them.
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
        type QList_QVariant = cxx_qt_lib::QList<cxx_qt_lib::QVariant>;
    }

    // SAFETY: cxx-qt-lib's helper constructs the object with its default
    // constructor.
    #[namespace = "rust::cxxqtlib1"]
    unsafe extern "C++" {
        include!("cxx-qt-lib/common.h");
        #[rust_name = "new_text_entry_view"]
        fn make_unique() -> UniquePtr<TextEntryView>;
    }

    // The enums are reached in QML as `TextEntryView.<value>`; value names
    // are unique across them.

    /// What text entry asks for.
    #[qenum(TextEntryView)]
    enum Subject {
        Name,
        Password,
    }

    #[qenum(TextEntryView)]
    enum KeyKind {
        CharacterKey,
        BackspaceKey,
        ShiftKey,
        PageKey,
        SpaceKey,
        LeftKey,
        RightKey,
        DoneKey,
        RevealKey,
    }

    #[qenum(TextEntryView)]
    enum Shift {
        ShiftOff,
        ShiftOnce,
        ShiftLock,
    }

    // SAFETY: the declarations below are generated into C++ by cxx-qt and
    // implemented in Rust.
    #[auto_cxx_name]
    #[namespace = "hearth"]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_uncreatable]
        #[qproperty(bool, open, READ = open, NOTIFY = open_changed)]
        #[qproperty(Subject, subject, READ = subject, NOTIFY = subject_changed)]
        #[qproperty(QList_QVariant, keys, READ = keys, NOTIFY = keys_changed)]
        #[qproperty(Shift, shift, READ = shift, NOTIFY = shift_changed)]
        #[qproperty(bool, symbols, READ = symbols, NOTIFY = symbols_changed)]
        #[qproperty(i32, focus, READ = focus, NOTIFY = focus_changed)]
        #[qproperty(QList_i32, pressed, READ = pressed, NOTIFY = pressed_changed)]
        #[qproperty(QString, text, READ = text, NOTIFY = text_changed)]
        #[qproperty(i32, caret, READ = caret, NOTIFY = caret_changed)]
        #[qproperty(QStringList, variants, READ = variants, NOTIFY = variants_changed)]
        #[qproperty(i32, variants_row, READ = variants_row, NOTIFY = variants_changed)]
        #[qproperty(i32, variants_column, READ = variants_column, NOTIFY = variants_changed)]
        #[qproperty(i32, variants_chosen, READ = variants_chosen, NOTIFY = variants_chosen_changed)]
        #[qproperty(bool, ready, READ = ready, NOTIFY = ready_changed)]
        #[qproperty(bool, empty, READ = empty, NOTIFY = empty_changed)]
        #[qproperty(i32, minimum, READ = minimum, NOTIFY = subject_changed)]
        #[qproperty(bool, password, READ = password, NOTIFY = subject_changed)]
        #[qproperty(bool, revealed, READ = revealed, NOTIFY = revealed_changed)]
        #[qproperty(bool, touch, READ = touch, NOTIFY = touch_changed)]
        type TextEntryView = super::TextEntryViewRust;

        fn open(self: &TextEntryView) -> bool;
        fn subject(self: &TextEntryView) -> Subject;
        /// The keys, each `{ kind: KeyKind, label: string, row: int, column:
        /// int, columns: int, allowed: bool }` on the twelve by five grid;
        /// `label` is what a character key types now, and `allowed` whether
        /// the text may hold it.
        fn keys(self: &TextEntryView) -> QList_QVariant;
        fn shift(self: &TextEntryView) -> Shift;
        /// Whether the symbols show rather than the letters.
        fn symbols(self: &TextEntryView) -> bool;
        /// An index in `keys`; -1 while a finger was the last to act.
        fn focus(self: &TextEntryView) -> i32;
        /// The keys held, as indexes in `keys`.
        fn pressed(self: &TextEntryView) -> QList_i32;
        /// What the field shows: dots for what a password hides.
        fn text(self: &TextEntryView) -> QString;
        /// In UTF-16 units of `text`.
        fn caret(self: &TextEntryView) -> i32;
        /// The forms of the letter held; empty while they do not show.
        fn variants(self: &TextEntryView) -> QStringList;
        /// Where the forms show, one a column, and the first one's column.
        fn variants_row(self: &TextEntryView) -> i32;
        fn variants_column(self: &TextEntryView) -> i32;
        /// An index in `variants`.
        fn variants_chosen(self: &TextEntryView) -> i32;
        /// Whether Done gives the text back.
        fn ready(self: &TextEntryView) -> bool;
        fn empty(self: &TextEntryView) -> bool;
        /// The least number of characters.
        fn minimum(self: &TextEntryView) -> i32;
        fn password(self: &TextEntryView) -> bool;
        /// Whether the whole password shows.
        fn revealed(self: &TextEntryView) -> bool;
        /// Whether a finger was the last to act.
        fn touch(self: &TextEntryView) -> bool;

        #[qsignal]
        fn open_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn subject_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn keys_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn shift_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn symbols_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn focus_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn pressed_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn text_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn caret_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn variants_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn variants_chosen_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn ready_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn empty_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn revealed_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn touch_changed(self: Pin<&mut TextEntryView>);
    }
}

pub use ffi::TextEntryView;
