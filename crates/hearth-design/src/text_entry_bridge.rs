//! The `TextEntryView` QObject, implemented in `crate::text_entry::view`: its
//! declarations to C++ are unsafe code.

#![allow(unsafe_code)]

use crate::text_entry::view::TextEntryViewRust;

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

    /// The faces of the keyboard, whose values are indexes in `faces`.
    #[qenum(TextEntryView)]
    enum Face {
        LettersFace,
        CapitalsFace,
        SymbolsFace,
    }

    #[qenum(TextEntryView)]
    enum KeyKind {
        CharacterKey,
        BackspaceKey,
        ShiftKey,
        PageKey,
        ArrangementKey,
        SpaceKey,
        ColonKey,
        LeftKey,
        RightKey,
        DoneKey,
        EnterKey,
        SideKey,
        RevealKey,
    }

    /// What a finger does.
    #[qenum(TextEntryView)]
    enum TouchPhase {
        TouchDown,
        TouchMoved,
        TouchUp,
        TouchCancelled,
    }

    #[qenum(TextEntryView)]
    enum Shift {
        ShiftOff,
        ShiftOnce,
        ShiftLock,
    }

    /// The keys of a hardware keyboard that programs give a meaning, as
    /// `Qt::Key` numbers them; cxx asserts that they match Qt's.
    #[namespace = "Qt"]
    #[repr(i32)]
    enum Key {
        #[cxx_name = "Key_Escape"]
        Escape = 0x0100_0000,
        #[cxx_name = "Key_Return"]
        Return = 0x0100_0004,
        #[cxx_name = "Key_Enter"]
        Enter = 0x0100_0005,
        #[cxx_name = "Key_Backspace"]
        Backspace = 0x0100_0003,
        #[cxx_name = "Key_Delete"]
        Delete = 0x0100_0007,
        #[cxx_name = "Key_Home"]
        Home = 0x0100_0010,
        #[cxx_name = "Key_End"]
        End = 0x0100_0011,
        #[cxx_name = "Key_Left"]
        Left = 0x0100_0012,
        #[cxx_name = "Key_Up"]
        Up = 0x0100_0013,
        #[cxx_name = "Key_Right"]
        Right = 0x0100_0014,
        #[cxx_name = "Key_Down"]
        Down = 0x0100_0015,
    }

    // SAFETY: `Qt::Key` is an existing enum; declaring it only makes cxx
    // check the values above against Qt's header.
    #[namespace = "Qt"]
    unsafe extern "C++" {
        include!(<QtCore/qnamespace.h>);
        type Key;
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
        #[qproperty(QList_QVariant, faces, READ = faces, NOTIFY = faces_changed)]
        #[qproperty(QList_QVariant, labels, READ = labels, NOTIFY = labels_changed)]
        #[qproperty(Face, face, READ = face, NOTIFY = face_changed)]
        #[qproperty(Shift, shift, READ = shift, NOTIFY = shift_changed)]
        #[qproperty(i32, focus, READ = focus, NOTIFY = focus_changed)]
        #[qproperty(bool, focus_has_forms, READ = focus_has_forms, NOTIFY = focus_has_forms_changed)]
        #[qproperty(QList_i32, pressed, READ = pressed, NOTIFY = pressed_changed)]
        #[qproperty(QString, text, READ = text, NOTIFY = text_changed)]
        #[qproperty(i32, caret, READ = caret, NOTIFY = caret_changed)]
        #[qproperty(QStringList, variants, READ = variants, NOTIFY = variants_changed)]
        #[qproperty(i32, variants_row, READ = variants_row, NOTIFY = variants_changed)]
        #[qproperty(i32, variants_column, READ = variants_column, NOTIFY = variants_changed)]
        #[qproperty(i32, variants_chosen, READ = variants_chosen, NOTIFY = variants_chosen_changed)]
        #[qproperty(bool, ready, READ = ready, NOTIFY = ready_changed)]
        #[qproperty(bool, empty, READ = empty, NOTIFY = empty_changed)]
        #[qproperty(i32, minimum, READ = minimum, NOTIFY = minimum_changed)]
        #[qproperty(bool, password, READ = password, NOTIFY = password_changed)]
        #[qproperty(bool, revealed, READ = revealed, NOTIFY = revealed_changed)]
        #[qproperty(bool, touch, READ = touch, NOTIFY = touch_changed)]
        type TextEntryView = super::TextEntryViewRust;

        fn open(self: &TextEntryView) -> bool;
        /// The faces of the keyboard: small letters, capitals, symbols. They
        /// stay the same while text entry is open, so that a change of face
        /// costs no more than showing another. A face is a list of keys, each
        /// `{ kind: KeyKind, row: int, column: int, columns: int, allowed:
        /// bool }` on the twelve by five grid; `allowed` tells whether the
        /// text may hold the character.
        fn faces(self: &TextEntryView) -> QList_QVariant;
        /// What each key of each face reads: its character or the name of the
        /// arrangement, empty for the others. Only this changes with the
        /// arrangement.
        fn labels(self: &TextEntryView) -> QList_QVariant;
        /// The one that shows, an index in `faces`.
        fn face(self: &TextEntryView) -> Face;
        fn shift(self: &TextEntryView) -> Shift;
        /// An index in the keys of the face; -1 while a finger was the last to act.
        fn focus(self: &TextEntryView) -> i32;
        /// Whether the focused key, held, opens the forms of its letter.
        fn focus_has_forms(self: &TextEntryView) -> bool;
        /// The keys held, as indexes in the keys of the face.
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
        fn minimum_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn password_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn faces_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn labels_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn shift_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn face_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn focus_changed(self: Pin<&mut TextEntryView>);
        #[qsignal]
        fn focus_has_forms_changed(self: Pin<&mut TextEntryView>);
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

pub use ffi::{Key as HardwareKey, TextEntryView, TouchPhase};
