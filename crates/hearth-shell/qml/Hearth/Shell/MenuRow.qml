import QtQuick
import Hearth.Design

// A row of a list: a label, then what it holds, if anything: a value, which
// left and right cycle unless told otherwise, a toggle, the check of the
// choice made in a list, or the caret of the page it opens. A value too long to stand beside its label goes under it,
// smaller, in the same height.
RowFrame {
    id: root

    property alias text: label.text
    property alias textElide: label.elide
    // Empty for a row without a value.
    property string value: ""
    property real valueMaxWidth: Infinity
    // Whether left and right change the value.
    property bool cycles: value !== "" && !toggles
    property bool toggles: false
    // Whether the toggle is on.
    property bool on: false
    property bool checked: false
    property bool opensPage: false
    readonly property real chevronsWidth: 2 * (metrics.chevronSize + choice.spacing) - metrics.chevronOffset
    readonly property real toggleRoom: toggles ? metrics.toggleWidth + choice.spacing : 0
    // What the label and the value share, the chevrons counted focused or
    // not, so that focus moves nothing.
    readonly property real room: width - contentX - metrics.rowPadding - (cycles ? chevronsWidth : 0) - toggleRoom
    readonly property bool stacked: value !== "" && label.implicitWidth + metrics.rowPadding + Math.min(valueSize.advanceWidth, valueMaxWidth) > room

    TextMetrics {
        id: valueSize

        font: label.font
        text: root.value
    }

    UiText {
        id: label

        anchors.left: parent.left
        anchors.right: choice.visible && !root.stacked ? choice.left : parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.verticalCenterOffset: root.stacked ? -root.metrics.captionLine / 2 : 0
        anchors.leftMargin: root.contentX
        anchors.rightMargin: root.metrics.rowPadding + (root.stacked ? root.toggleRoom : 0)
        metrics: root.metrics
        textStyle: UiText.Body
        elide: Text.ElideRight
        color: root.tint
    }

    Row {
        id: choice

        readonly property bool cycles: root.cycles && root.focused && !root.held
        readonly property real valueOffset: root.stacked ? root.metrics.bodyLine / 2 : 0
        readonly property color tint: root.focused || root.held ? root.tint : Tokens.textSecondary

        visible: root.value !== "" || root.toggles || root.checked || root.opensPage
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        // The stroke of the last chevron ends where the values end.
        anchors.rightMargin: root.metrics.rowPadding - (cycles || root.opensPage ? root.metrics.chevronOffset : 0)
        spacing: root.toggles ? root.metrics.space3 : root.metrics.space2

        Icon {
            visible: choice.cycles
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: choice.valueOffset
            size: root.metrics.chevronSize
            name: "caret-left"
            color: choice.tint
        }

        UiText {
            visible: root.value !== ""
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: choice.valueOffset
            width: Math.min(implicitWidth, root.valueMaxWidth, root.room)
            metrics: root.metrics
            textStyle: root.stacked ? UiText.Caption : UiText.Body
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
            visible: root.checked
            anchors.verticalCenter: parent.verticalCenter
            size: root.metrics.chevronSize
            name: "check"
            color: choice.tint
        }

        Icon {
            visible: choice.cycles || root.opensPage
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: choice.valueOffset
            size: root.metrics.chevronSize
            name: "caret-right"
            color: choice.tint
        }
    }
}
