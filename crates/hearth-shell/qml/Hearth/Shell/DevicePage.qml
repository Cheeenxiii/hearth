import QtQuick
import Hearth.Design
import Hearth.Shell

// The page of a controller or a keyboard paired over Bluetooth.
Item {
    id: root

    required property Metrics metrics
    required property bool shown
    // One of the shell's `devices`.
    required property var device
    required property bool focused
    property string name: ""

    // Kept while the page fades out after the focus has left its device.
    Binding on name {
        when: root.shown
        value: root.device?.name ?? ""
        restoreMode: Binding.RestoreNone
    }

    UiText {
        x: root.metrics.rowPadding
        width: parent.width - 2 * x
        metrics: root.metrics
        textStyle: UiText.Heading
        elide: Text.ElideRight
        text: root.name
    }

    MenuRow {
        y: root.metrics.headingLine + root.metrics.space4
        width: parent.width
        metrics: root.metrics
        text: qsTr("Forget this device")
        focused: root.focused
    }
}
