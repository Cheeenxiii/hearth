import QtQuick
import Hearth.Design

// A row of a list the player chooses from: a label, smaller under it what
// tells it from its like, and on the right a value and a check, if any. A
// value too long to stand beside its label goes under it, still at the
// right, where nothing else is.
RowFrame {
    id: root

    // The player whose dot leads the row; 0 for none.
    property int player: 0
    property alias text: label.text
    property string detail: ""
    property string value: ""
    property bool checked: false
    property color checkColor: tint

    // What the label and the value share, beside the check.
    readonly property real room: width - contentX - metrics.rowPadding - (checked ? metrics.chevronSize + trailing.spacing : 0)
    readonly property bool stacked: value !== "" && detail === "" && label.implicitWidth + metrics.space3 + valueSize.advanceWidth > room

    leadingWidth: player > 0 ? metrics.iconRow : 0

    TextMetrics {
        id: valueSize

        font: label.font
        text: root.value
    }

    PlayerDot {
        visible: root.player > 0
        x: root.metrics.rowPadding + (root.leadingWidth - width) / 2
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
        player: root.player
    }

    Column {
        x: root.contentX
        anchors.verticalCenter: parent.verticalCenter
        width: root.room - (root.value !== "" && !root.stacked ? root.metrics.space3 + valueSize.advanceWidth : 0)

        UiText {
            id: label

            width: parent.width
            metrics: root.metrics
            elide: Text.ElideRight
            color: root.tint
        }

        UiText {
            visible: text !== ""
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Caption
            elide: Text.ElideRight
            horizontalAlignment: root.stacked ? Text.AlignRight : Text.AlignLeft
            color: root.stacked && root.focused ? root.tint : Tokens.textSecondary
            text: root.stacked ? root.value : root.detail
        }
    }

    Row {
        id: trailing

        anchors.right: parent.right
        anchors.rightMargin: root.metrics.rowPadding
        anchors.verticalCenter: parent.verticalCenter
        spacing: root.metrics.space2

        UiText {
            visible: root.value !== "" && !root.stacked
            anchors.verticalCenter: parent.verticalCenter
            metrics: root.metrics
            color: root.focused ? root.tint : Tokens.textSecondary
            text: root.value
        }

        Icon {
            visible: root.checked
            anchors.verticalCenter: parent.verticalCenter
            size: root.metrics.chevronSize
            name: "check"
            color: root.checkColor
        }
    }
}
