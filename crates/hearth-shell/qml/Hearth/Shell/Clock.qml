import QtQuick
import Hearth.Shell

// The time of day, hours and minutes in the locale's hour cycle.
UiText {
    font.pixelSize: metrics.clockSize
    font.features: {
        "pnum": 1
    }
    bold: true
    text: WallClock.time
}
