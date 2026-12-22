import QtQuick
import Hearth.Design

// A slot of the recent row with no game: focusable, nothing drawn in it.
Rectangle {
    id: root

    required property Metrics metrics
    property bool focused: false

    radius: metrics.radiusLarge
    color: Tokens.bgRaised

    FocusRing {
        visible: root.focused
        metrics: root.metrics
        targetRadius: root.radius
    }
}
