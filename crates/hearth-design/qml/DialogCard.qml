import QtQuick
import Hearth.Design

// The surface of a dialog: a column inside its padding, which grows into place
// as it appears.
Rectangle {
    id: root

    required property Metrics metrics
    required property bool shown
    property alias spacing: column.spacing
    default property alias content: column.data

    width: metrics.dialogWidth
    height: column.implicitHeight + 2 * metrics.dialogPadding
    radius: metrics.radiusDialog
    color: Tokens.bgElevated
    scale: shown || Motion.reduced ? 1 : Tokens.dialogScale

    Behavior on scale {
        enabled: !Motion.reduced

        SpringAnimation {
            spring: Tokens.liftSpring
            damping: Tokens.liftDamping
            epsilon: Tokens.liftEpsilon
        }
    }

    Column {
        id: column

        anchors.fill: parent
        anchors.margins: root.metrics.dialogPadding
        spacing: root.metrics.narrow ? root.metrics.space4 : root.metrics.space5
    }
}
