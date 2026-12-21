import QtQuick
import QtQuick.Effects

// A monochrome icon from the crate's assets, drawn in `color`.
Item {
    id: root

    required property url source
    required property real size
    property color color

    width: size
    height: size

    Image {
        id: glyph

        anchors.fill: parent
        source: root.source
        sourceSize: Qt.size(root.size, root.size)
        visible: false
    }

    // The icons are black on transparent: brightness makes them white,
    // colorization then tints them.
    MultiEffect {
        anchors.fill: parent
        source: glyph
        brightness: 1
        colorization: 1
        colorizationColor: root.color
    }
}
