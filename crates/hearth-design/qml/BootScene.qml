import QtQuick
import Hearth.Design

// The wordmark alone, on every output, while the console starts, restarts or
// powers off.
Rectangle {
    id: root

    required property Metrics metrics

    color: Tokens.bgBase

    Wordmark {
        anchors.centerIn: parent
        metrics: root.metrics
    }
}
