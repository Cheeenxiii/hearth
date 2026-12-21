import QtQuick
import Hearth.Design

// Indeterminate progress: the progress_activity icon, turning.
Icon {
    id: root

    required property Metrics metrics

    size: metrics.iconSize
    source: "qrc:/assets/material-symbols/progress_activity.svg"
    color: Tokens.textSecondary

    RotationAnimation on rotation {
        from: 0
        to: 360
        duration: Tokens.spinnerPeriod
        loops: Animation.Infinite
        running: root.visible
    }
}
