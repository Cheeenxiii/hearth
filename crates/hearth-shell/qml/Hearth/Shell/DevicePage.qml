import QtQuick
import Hearth.Design
import Hearth.Shell

// The page of a controller or a keyboard paired over Bluetooth.
Item {
    id: root

    required property Metrics metrics
    // One of the shell's `devices`.
    required property var device
    required property bool focused

    UiText {
        x: root.metrics.rowPadding
        width: parent.width - 2 * x
        metrics: root.metrics
        textStyle: UiText.Heading
        elide: Text.ElideRight
        text: root.device?.name ?? ""
    }

    MenuRow {
        y: root.metrics.headingLine + root.metrics.space4
        width: parent.width
        metrics: root.metrics
        text: qsTr("Forget this device")
        focused: root.focused
    }
}
