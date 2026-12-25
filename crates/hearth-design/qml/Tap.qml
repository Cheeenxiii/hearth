import QtQuick
import Hearth.Design

// A finger on its parent, which reaches at least `touchTarget` each way. It
// taps as it lifts, unless it moved as far as a scroll takes to start.
TapHandler {
    required property Metrics metrics

    // However long it stays.
    longPressThreshold: 0
    acceptedDevices: PointerDevice.TouchScreen
    margin: Math.max(0, metrics.touchTarget - Math.min(parent.width, parent.height)) / 2
}
