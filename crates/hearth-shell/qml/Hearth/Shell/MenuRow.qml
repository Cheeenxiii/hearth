import QtQuick
import Hearth.Design

// A row of a list: a label, then what it holds, if anything: a value, which
// left and right cycle, a toggle, or the caret of the page it opens.
RowFrame {
    id: root

    property alias text: label.text
    // Empty for a row without a value.
    property string value: ""
    // The value has the room that the label leaves it, up to this.
    property real valueMaxWidth: Infinity
    property bool toggles: false
    // Whether the toggle is on.
    property bool on: false
    property bool opensPage: false

    UiText {
        id: label

        anchors.left: parent.left
        anchors.right: choice.visible ? choice.left : parent.right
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

        readonly property bool cycles: root.value !== "" && root.focused && !root.held
        readonly property color tint: root.focused || root.held ? root.tint : Tokens.textSecondary

        visible: root.value !== "" || root.toggles || root.opensPage
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        // The stroke of the last chevron ends where the values end.
        anchors.rightMargin: root.metrics.rowPadding - (cycles || root.opensPage ? root.metrics.chevronOffset : 0)
        spacing: root.metrics.space2

        Icon {
            visible: choice.cycles
            anchors.verticalCenter: parent.verticalCenter
            size: root.metrics.chevronSize
            name: "caret-left"
            color: choice.tint
        }

        UiText {
            // What is left beside the label and its margins, and the
            // chevrons.
            readonly property real room: root.width - root.contentX - label.implicitWidth - 2 * root.metrics.rowPadding - (choice.cycles ? 2 * (root.metrics.chevronSize + choice.spacing) - root.metrics.chevronOffset : 0)

            visible: root.value !== ""
            anchors.verticalCenter: parent.verticalCenter
            width: Math.max(0, Math.min(implicitWidth, root.valueMaxWidth, room))
            metrics: root.metrics
            textStyle: UiText.Body
            elide: Text.ElideRight
            color: choice.tint
            text: root.value
        }

        Toggle {
            visible: root.toggles
            anchors.verticalCenter: parent.verticalCenter
            metrics: root.metrics
            on: root.on
        }

        Icon {
            visible: choice.cycles || root.opensPage
            anchors.verticalCenter: parent.verticalCenter
            size: root.metrics.chevronSize
            name: "caret-right"
            color: choice.tint
        }
    }
}
