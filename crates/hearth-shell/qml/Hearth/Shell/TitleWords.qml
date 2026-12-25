pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// The name of a title and a few facts about it, beside its cover on a narrow
// screen.
Column {
    id: root

    required property Metrics metrics
    required property string name
    required property list<string> facts
    // The height that the name leaves to the facts, or takes from them.
    required property real room

    spacing: metrics.space3

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        wrapMode: Text.Wrap
        maximumLineCount: Math.max(1, Math.min(3, Math.floor((root.room - facts.height - root.spacing) / root.metrics.titleLine)))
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
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                text: modelData
            }
        }
    }
}
