import QtQuick
import Hearth.Design

// A game's tile. Without art, it is a flat tile in the game's key colour
// with its title. A launch that takes long shows a spinner over a scrim.
Rectangle {
    id: root

    required property Metrics metrics
    required property string name
    required property int hue
    property bool focused: false
    property bool paused: false
    property bool spinner: false
    property bool showsTitle: true

    radius: metrics.radiusLarge
    color: Qt.hsla(hue / 360, Tokens.keySaturation, Tokens.keyLightness, 1)

    UiText {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: root.metrics.space4
        visible: root.showsTitle
        metrics: root.metrics
        textStyle: UiText.Heading
        text: root.name
        wrapMode: Text.Wrap
        maximumLineCount: 3
        elide: Text.ElideRight
    }

    Rectangle {
        x: root.metrics.space3
        y: root.metrics.space3
        visible: root.paused
        width: badge.implicitWidth + 2 * root.metrics.space3
        height: badge.implicitHeight + root.metrics.space1
        radius: root.metrics.radiusSmall
        color: Tokens.accent

        UiText {
            id: badge

            anchors.centerIn: parent
            metrics: root.metrics
            textStyle: UiText.Caption
            bold: true
            color: Tokens.textOnAccent
            text: qsTr("Paused")
        }
    }

    Rectangle {
        anchors.fill: parent
        radius: root.radius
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

    FocusRing {
        visible: root.focused
        metrics: root.metrics
        targetRadius: root.radius
    }
}
