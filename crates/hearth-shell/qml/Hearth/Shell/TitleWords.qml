pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// The name of a title and a few facts about it, beside its cover.
Column {
    id: root

    required property Metrics metrics
    required property string name
    required property list<string> facts
    property int nameStyle: UiText.Title
    required property int nameLines
    property color factsColor: Tokens.textSecondary

    // The lines of a name in title type that leave the facts their place in `room`.
    function linesIn(room: real): int {
        return Math.max(1, Math.min(3, Math.floor((room - facts.height - spacing) / metrics.titleLine)));
    }

    spacing: metrics.space3

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: root.nameStyle
        wrapMode: Text.Wrap
        maximumLineCount: root.nameLines
        elide: Text.ElideRight
        text: root.name
    }

    Column {
        id: facts

        width: parent.width

        Repeater {
            model: root.facts

            delegate: UiText {
                required property string modelData

                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Label
                color: root.factsColor
                wrapMode: Text.Wrap
                text: modelData
            }
        }
    }
}
