import QtQuick
import Hearth.Design
import Hearth.Shell

// What a dialog about a game starts with: its art, then the question and
// one line about it.
Row {
    id: root

    required property Metrics metrics
    required property string name
    required property int hue
    property url cover
    required property string question
    // Empty for none.
    property string detail: ""

    spacing: metrics.space4

    GameTile {
        width: root.metrics.dialogArt
        height: root.metrics.dialogArt
        radius: root.metrics.radiusMedium
        metrics: root.metrics
        name: root.name
        hue: root.hue
        cover: root.cover
        showsTitle: false
    }

    Column {
        anchors.verticalCenter: parent.verticalCenter
        width: parent.width - root.metrics.dialogArt - parent.spacing

        UiText {
            width: parent.width
            metrics: root.metrics
            textStyle: UiText.Title
            wrapMode: Text.Wrap
            maximumLineCount: 2
            elide: Text.ElideRight
            text: root.question
        }

        UiText {
            width: parent.width
            visible: root.detail !== ""
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.textSecondary
            elide: Text.ElideRight
            text: root.detail
        }
    }
}
