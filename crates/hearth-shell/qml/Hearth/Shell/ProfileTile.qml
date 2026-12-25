import QtQuick
import Hearth.Design

// A profile in a row of profiles: its avatar, then its name on at most two
// lines. The focus ring stays inside the column. A change to this profile that
// takes long shows a spinner over a scrim.
Item {
    id: root

    required property Metrics metrics
    required property string name
    // The room for the focus ring on each side of the disc.
    required property int ringRoom
    property alias picture: disc.picture
    property alias icon: disc.icon
    property alias focused: disc.focused
    property alias marked: disc.marked
    property alias surface: disc.surface
    property bool spinner: false
    property bool touched: false

    implicitHeight: disc.height + metrics.space3 + label.implicitHeight

    Avatar {
        id: disc

        x: root.ringRoom
        width: root.width - 2 * x
        metrics: root.metrics
        transform: Lift {
            target: disc
            focused: disc.focused
            touched: root.touched
            focusScale: Tokens.tileFocusScale
        }

        Rectangle {
            anchors.fill: parent
            radius: disc.radius
            color: Tokens.scrim
            opacity: root.spinner ? 1 : 0
            visible: opacity > 0

            Behavior on opacity {
                NumberAnimation {
                    duration: Tokens.durationBase
                    easing.type: Tokens.easingEnter
                }
            }

            Spinner {
                anchors.centerIn: parent
                metrics: root.metrics
                color: Tokens.textPrimary
            }
        }
    }

    UiText {
        id: label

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
