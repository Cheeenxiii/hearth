import QtQuick
import Hearth.Design

// A row of a panel's or a dialog's list: a label, and an optional value that
// left and right cycle.
RowFrame {
    id: root

    property alias text: label.text
    // Empty for a row without a value.
    property string value: ""

    UiText {
        id: label

        anchors.left: parent.left
        anchors.right: root.value !== "" ? choice.left : parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.leftMargin: root.contentX
        anchors.rightMargin: root.metrics.rowPadding
        metrics: root.metrics
        textStyle: UiText.Body
        elide: Text.ElideRight
        color: root.tint
    }

    Row {
        id: choice

        readonly property bool cycles: root.focused && !root.held
        readonly property color tint: root.focused || root.held ? root.tint : Tokens.textSecondary

        visible: root.value !== ""
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        // The stroke of the right chevron ends where the values end.
        anchors.rightMargin: root.metrics.rowPadding - (cycles ? root.metrics.chevronOffset : 0)
        spacing: root.metrics.space2

        Icon {
            visible: choice.cycles
            anchors.verticalCenter: parent.verticalCenter
            size: root.metrics.chevronSize
            name: "caret-left"
            color: choice.tint
        }

        UiText {
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(implicitWidth, root.metrics.panelValueMaxWidth)
            metrics: root.metrics
            textStyle: UiText.Body
            elide: Text.ElideRight
            color: choice.tint
            text: root.value
        }

        Icon {
            visible: choice.cycles
            anchors.verticalCenter: parent.verticalCenter
            size: root.metrics.chevronSize
            name: "caret-right"
            color: choice.tint
        }
    }
}
