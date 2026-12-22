import QtQuick
import Hearth.Design

// A row of a list: a label, then what it holds, if anything: a value, which
// left and right cycle unless told otherwise, a toggle, or the caret of the
// page it opens, which may follow a value. A value too long to stand beside
// its label goes under it, smaller, on as many lines as it takes.
RowFrame {
    id: root

    property alias text: label.text
    property alias textElide: label.elide
    // Empty for a row without a value.
    property string value: ""
    property real valueMaxWidth: Infinity
    property bool toggles: false
    // Whether the toggle is on.
    property bool on: false
    property bool opensPage: false
    // Whether left and right change the value.
    property bool cycles: value !== "" && !toggles && !opensPage
    readonly property real chevronsWidth: 2 * (metrics.chevronSize + choice.spacing) - metrics.chevronOffset
    readonly property real toggleRoom: toggles ? metrics.toggleWidth + choice.spacing : 0
    // What the label and the value share, the chevrons counted focused or
    // not, so that focus moves nothing.
    readonly property real room: width - contentX - metrics.rowPadding - (cycles ? chevronsWidth : 0) - (opensPage ? metrics.chevronSize + choice.spacing : 0) - toggleRoom
    readonly property bool stacked: stacks(text, value)

    // Whether this row would put `value` under the label `text`.
    function stacks(text: string, value: string): bool {
        // A call does not make a binding follow the font.
        void body.font;
        return value !== "" && body.advanceWidth(text) + metrics.rowPadding + Math.min(body.advanceWidth(value), valueMaxWidth) > room;
    }

    textHeight: metrics.bodyLine + (stacked ? valueText.lineCount * metrics.captionLine : 0)

    FontMetrics {
        id: body

        font: label.font
    }

    UiText {
        id: label

        anchors.left: parent.left
        anchors.right: choice.visible && !root.stacked ? choice.left : parent.right
        anchors.verticalCenter: parent.verticalCenter
        anchors.verticalCenterOffset: (root.metrics.bodyLine - root.textHeight) / 2
        anchors.leftMargin: root.contentX
        anchors.rightMargin: root.metrics.rowPadding + (root.stacked ? root.toggleRoom : 0)
        metrics: root.metrics
        textStyle: UiText.Body
        elide: Text.ElideRight
        color: root.tint
    }

    Row {
        id: choice

        readonly property bool showsChevrons: root.cycles && root.focused && !root.held
        readonly property real valueOffset: root.stacked ? root.metrics.bodyLine / 2 : 0
        readonly property color tint: root.focused || root.held ? root.tint : Tokens.textSecondary

        visible: root.value !== "" || root.toggles || root.opensPage
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        // The stroke of the last chevron ends where the values end.
        anchors.rightMargin: root.metrics.rowPadding - (showsChevrons || root.opensPage ? root.metrics.chevronOffset : 0)
        spacing: root.toggles ? root.metrics.space3 : root.metrics.space2

        Icon {
            visible: choice.showsChevrons
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: choice.valueOffset
            size: root.metrics.chevronSize
            name: "caret-left"
            color: choice.tint
        }

        UiText {
            id: valueText

            visible: root.value !== ""
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: choice.valueOffset
            width: Math.min(implicitWidth, root.valueMaxWidth, root.room)
            metrics: root.metrics
            textStyle: root.stacked ? UiText.Caption : UiText.Body
            horizontalAlignment: Text.AlignRight
            wrapMode: root.stacked ? Text.Wrap : Text.NoWrap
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
            visible: choice.showsChevrons || root.opensPage
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: choice.valueOffset
            size: root.metrics.chevronSize
            name: "caret-right"
            color: choice.tint
        }
    }
}
