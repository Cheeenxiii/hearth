import QtQuick

// The time of day, in the locale's short format.
UiText {
    id: root

    // The time is read every second, so it is right within a second of a
    // wake or a change of the clock.
    readonly property int readInterval: 1000

    function now() {
        return new Date().toLocaleTimeString(Qt.locale(), Locale.ShortFormat);
    }

    font.pixelSize: metrics.clockSize
    bold: true
    tabular: true
    text: now()

    Timer {
        interval: root.readInterval
        repeat: true
        running: true
        onTriggered: root.text = root.now()
    }
}
