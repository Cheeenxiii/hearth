import QtQuick
import Hearth.Design

// The volume or the brightness after a key of the console changed it.
Rectangle {
    id: root

    required property Metrics metrics
    property alias icon: icon.name
    // In percent; negative while there is nothing to adjust.
    required property int level
    property bool muted: false

    width: metrics.levelIndicatorWidth
    height: metrics.noticeHeight
    radius: metrics.radiusMedium
    color: Tokens.bgElevated

    Icon {
        id: icon

        anchors.left: parent.left
        anchors.leftMargin: root.metrics.space4
        anchors.verticalCenter: parent.verticalCenter
        size: root.metrics.iconSize
        color: Tokens.textPrimary
    }

    Rectangle {
        id: track

        anchors.left: icon.right
        anchors.leftMargin: root.metrics.space3
        anchors.right: value.left
        anchors.verticalCenter: parent.verticalCenter
        height: root.metrics.sliderTrack
        radius: height / 2
        color: Tokens.strokeStrong

        Rectangle {
            width: parent.width * Math.max(0, root.level) / 100
            height: parent.height
            radius: height / 2
            color: Tokens.accent
        }
    }

    UiText {
        id: value

        anchors.right: parent.right
        anchors.rightMargin: root.metrics.space4
        anchors.verticalCenter: parent.verticalCenter
        width: root.metrics.sliderValueWidth
        metrics: root.metrics
        textStyle: UiText.Label
        font.features: {
            "tnum": 1
        }
        horizontalAlignment: Text.AlignRight
        text: Strings.level(root.level, root.muted)
    }
}
