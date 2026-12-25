import QtQuick
import Hearth.Design

// The title of a game or an app as a paragraph gives it, in its `elidedText`:
// a narrow screen has room for one line of it.
TextMetrics {
    required property Metrics metrics
    required property UiText paragraph

    font: paragraph.font
    elide: metrics.narrow ? Text.ElideRight : Text.ElideNone
    elideWidth: paragraph.width
}
