import QtQuick

// The time of day, in the locale's short format.
UiText {
    id: root

    function now() {
        return new Date().toLocaleTimeString(Qt.locale(), Locale.ShortFormat);
    }

    font.pixelSize: metrics.clockSize
    bold: true
    tabular: true
    text: now()

    Timer {
        interval: 1000
        repeat: true
        running: true
        onTriggered: root.text = root.now()
    }
}
