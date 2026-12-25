import QtQuick
import Hearth.Design

// Elements of one kind, under their name.
Column {
    id: root

    required property Metrics metrics
    property alias name: heading.text

    spacing: root.metrics.space3

    UiText {
        id: heading

        metrics: root.metrics
        textStyle: UiText.Caption
        color: Tokens.textTertiary
    }
}
