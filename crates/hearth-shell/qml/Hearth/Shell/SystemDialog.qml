import QtQuick

// A dialog that an event of the system opens, over any other layer.
DialogTemplate {
    id: root

    // Whether no layer is over it.
    required property bool inFront

    active: shown && inFront

    // Over the power menu, unless that one opened later; it keeps its place
    // while it fades out.
    Binding {
        target: root
        property: "z"
        value: root.inFront ? 1 : 0
        when: root.shown
        restoreMode: Binding.RestoreNone
    }
}
