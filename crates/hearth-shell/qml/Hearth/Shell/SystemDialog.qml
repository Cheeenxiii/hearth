import QtQuick

// A dialog that an event of the system opens, over any other layer.
DialogTemplate {
    id: root

    // Whether no power menu is over it, as when that one opened later.
    required property bool overPowerMenu

    // It keeps its place while it fades out.
    Binding {
        target: root
        property: "z"
        value: root.overPowerMenu ? 1 : 0
        when: root.shown
        restoreMode: Binding.RestoreNone
    }
}
