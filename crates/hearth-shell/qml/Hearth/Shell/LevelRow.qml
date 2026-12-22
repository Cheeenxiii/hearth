import QtQuick
import Hearth.Design

// A row whose level left and right change: a slider, then the value.
RowFrame {
    id: root

    // In percent; negative while there is nothing to adjust.
    required property int level
    property bool muted: false
    readonly property bool adjustable: level >= 0

    Rectangle {
        id: track

        anchors.left: parent.left
        anchors.leftMargin: root.contentX
        anchors.right: value.left
        anchors.verticalCenter: parent.verticalCenter
        height: root.metrics.sliderTrack
        radius: height / 2
        color: Tokens.strokeStrong

        Rectangle {
            visible: root.adjustable
            width: knob.x + knob.width / 2
            height: parent.height
            radius: height / 2
            color: Tokens.accent
        }

        Rectangle {
            id: knob

            visible: root.adjustable
            anchors.verticalCenter: parent.verticalCenter
            x: (parent.width - width) * root.level / 100
            width: root.metrics.sliderKnob
            height: width
            radius: width / 2
            color: Tokens.accent
        }
    }

    TextMetrics {
        id: widest

        font: value.font
        text: Strings.muted
    }

    UiText {
        id: value

        anchors.right: parent.right
        anchors.rightMargin: root.metrics.rowPadding
        anchors.verticalCenter: parent.verticalCenter
        // The same in every row, so that the tracks are as long.
        width: Math.max(root.metrics.sliderValueWidth, Math.ceil(widest.advanceWidth))
        metrics: root.metrics
        textStyle: UiText.Body
        font.features: {
            "tnum": 1
        }
        horizontalAlignment: Text.AlignRight
        color: root.focused ? Tokens.textPrimary : Tokens.textSecondary
        text: root.adjustable ? root.muted ? Strings.muted : root.level : ""
    }
}
