import QtQuick
import Hearth.Design

// A row of a list the player chooses from: a label, smaller under it what
// tells it from its like, and on the right a value and a check, if any.
RowFrame {
    id: root

    // The player whose dot leads the row; 0 for none.
    property int player: 0
    property alias text: label.text
    property alias detail: detail.text
    property alias value: value.text
    property bool checked: false
    property color checkColor: tint

    leadingWidth: player > 0 || icon !== "" ? metrics.iconRow : 0

    PlayerDot {
        visible: root.player > 0
        x: root.metrics.rowPadding + (root.leadingWidth - width) / 2
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
        player: root.player
    }

    Column {
        anchors.left: parent.left
        anchors.leftMargin: root.contentX
        anchors.right: trailing.left
        anchors.rightMargin: root.metrics.space3
        anchors.verticalCenter: parent.verticalCenter

        UiText {
            id: label

            width: parent.width
            metrics: root.metrics
            elide: Text.ElideRight
            color: root.tint
        }

        UiText {
            id: detail

            visible: text !== ""
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Caption
            elide: Text.ElideRight
            color: Tokens.textSecondary
        }
    }

    Row {
        id: trailing

        anchors.right: parent.right
        anchors.rightMargin: root.metrics.rowPadding
        anchors.verticalCenter: parent.verticalCenter
        spacing: root.metrics.space2

        UiText {
            id: value

            anchors.verticalCenter: parent.verticalCenter
            metrics: root.metrics
            color: root.focused ? root.tint : Tokens.textSecondary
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
