import QtQuick
import Hearth.Design

// What a page is about, or what has the focus in it: its name and its facts.
Column {
    id: root

    required property Metrics metrics
    required property string name
    required property string facts
    property int lines: 1

    spacing: metrics.space2

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Display
        text: root.name
        wrapMode: root.lines > 1 ? Text.Wrap : Text.NoWrap
        maximumLineCount: root.lines
        elide: Text.ElideRight
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Label
        color: Tokens.textSecondary
        text: root.facts
        elide: Text.ElideRight
    }
}
