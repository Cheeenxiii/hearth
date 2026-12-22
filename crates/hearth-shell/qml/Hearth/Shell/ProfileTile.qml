import QtQuick
import Hearth.Design

// A profile in a row of profiles: its avatar, then its name on at most two
// lines, whose room is always kept. The focus ring stays inside the column.
Item {
    id: root

    required property Metrics metrics
    required property string name
    property alias avatar: disc.avatar
    property alias icon: disc.icon
    property alias focused: disc.focused
    property alias marked: disc.marked
    property alias surface: disc.surface
    readonly property real ringRoom: metrics.focusGap + metrics.focusRingWidth

    implicitHeight: disc.height + metrics.space3 + 2 * metrics.labelLine

    Avatar {
        id: disc

        x: root.ringRoom
        width: root.width - 2 * x
        metrics: root.metrics
    }

    UiText {
        anchors.top: disc.bottom
        anchors.topMargin: root.metrics.space3
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Label
        color: root.focused ? Tokens.textPrimary : Tokens.textSecondary
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.WordWrap
        maximumLineCount: 2
        elide: Text.ElideRight
        text: root.name
    }
}
