import QtQuick
import Hearth.Design

// The surface of a dialog: a column inside its padding.
Rectangle {
    id: root

    required property Metrics metrics
    default property alias content: column.data

    width: metrics.dialogWidth
    height: column.implicitHeight + 2 * metrics.space6
    radius: metrics.radiusDialog
    color: Tokens.bgElevated

    Column {
        id: column

        anchors.fill: parent
        anchors.margins: root.metrics.space6
        spacing: root.metrics.space5
    }
}
