import QtQuick
import Hearth.Design

// Indeterminate progress: the circle-notch icon, turning.
Icon {
    id: root

    required property Metrics metrics

    size: metrics.iconSize
    name: "circle-notch"
    color: Tokens.textSecondary

    RotationAnimation on rotation {
        from: 0
        to: 360
        duration: Tokens.spinnerPeriod
        loops: Animation.Infinite
        running: root.visible
    }
}
