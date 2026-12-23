import QtQuick
import Hearth.Design
import Hearth.Shell

// The time of day, hours and minutes in the locale's hour cycle.
UiText {
    font.pixelSize: metrics.clockSize
    font.features: {
        "pnum": 1
    }
    text: WallClock.time
}
