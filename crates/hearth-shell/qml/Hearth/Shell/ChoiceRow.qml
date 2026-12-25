import QtQuick
import Hearth.Design

// A row of a list the player chooses from: a label, smaller under it what
// tells it from its like, and on the right a value and a check, if any. They go
// down to the second line when the label needs the room.
RowFrame {
    id: root

    // The player whose dot leads the row; 0 for none.
    property int player: 0
    property alias text: label.text
    property alias detail: detail.text
    // The file of the picture of the profile that the detail names; null without one.
    property var avatar: null
    property alias value: value.text
    property bool checked: false
    property color checkColor: tint

    readonly property real room: width - contentX - metrics.rowPadding
    readonly property real besideTrailing: room - trailing.width - metrics.space3
    readonly property bool stacked: stacks(root.text, root.value, root.checked)

    // Whether this row would put `value` under the label `text`.
    function stacks(text: string, value: string, checked: bool): bool {
        // A call does not make a binding follow the font.
        void body.font;
        return value !== "" && body.advanceWidth(text) + metrics.space3 + body.advanceWidth(value) + (checked ? trailing.spacing + metrics.chevronSize : 0) > room;
    }

    leadingWidth: player > 0 || icon !== "" ? metrics.iconRow : 0
    textHeight: metrics.bodyLine + (root.detail !== "" || stacked ? metrics.captionLine : 0)

    FontMetrics {
        id: body

        font: label.font
    }

    PlayerDot {
        visible: root.player > 0
        x: root.metrics.rowPadding + (root.leadingWidth - width) / 2
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
        player: root.player
    }

    Item {
        x: root.contentX
        anchors.verticalCenter: parent.verticalCenter
        height: root.textHeight

        UiText {
            id: label

            width: root.stacked ? root.room : root.besideTrailing
            height: root.metrics.bodyLine
            metrics: root.metrics
            elide: Text.ElideRight
            color: root.tint
        }

        UiText {
            id: detail

            anchors.top: label.bottom
            visible: text !== ""
            x: picture.visible ? picture.width + root.metrics.space2 : 0
            width: root.besideTrailing - x
            height: root.metrics.captionLine
            metrics: root.metrics
            textStyle: UiText.Caption
            elide: Text.ElideRight
            color: Tokens.textSecondary
        }

        Avatar {
            id: picture

            anchors.top: label.bottom
            visible: root.avatar !== null
            width: root.metrics.captionLine
            metrics: root.metrics
            picture: root.avatar ?? ""
        }
    }

    Row {
        id: trailing

        anchors.right: parent.right
        anchors.rightMargin: root.metrics.rowPadding
        anchors.verticalCenter: parent.verticalCenter
        anchors.verticalCenterOffset: root.stacked ? root.metrics.bodyLine / 2 : 0
        spacing: root.metrics.space2

        UiText {
            id: value

            anchors.verticalCenter: parent.verticalCenter
            metrics: root.metrics
            textStyle: root.stacked ? UiText.Caption : UiText.Body
            color: root.focused || root.held ? root.tint : Tokens.textSecondary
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
