pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design

// A key of the on-screen keyboard. Lit (pressed or focused) it inverts at
// once, and fades back.
Rectangle {
    id: root

    required property Metrics metrics
    required property int buttonLabels
    property int kind: TextEntryView.CharacterKey
    // The character; the other kinds draw `icon` or `word`.
    property string character: ""
    property string icon: ""
    property string word: ""
    property bool lit: false
    // Whether pressing the key does something now.
    property bool ready: true
    property bool showsGlyph: false
    property color tint: ready ? Tokens.textPrimary : Tokens.textDisabled
    property color glyphTint: ready ? Tokens.textSecondary : Tokens.textDisabled

    radius: metrics.radiusMedium
    color: [TextEntryView.CharacterKey, TextEntryView.SpaceKey, TextEntryView.ColonKey].includes(kind) ? Tokens.bgElevated : Tokens.bgRaised

    states: State {
        name: "lit"
        when: root.lit

        PropertyChanges {
            root.color: Tokens.focusFill
            root.tint: Tokens.textOnFocus
            root.glyphTint: Tokens.textOnFocus
        }
    }
    transitions: Transition {
        from: "lit"

        ColorAnimation {
            properties: "color,tint,glyphTint"
            duration: Tokens.durationFast
        }
    }

    UiText {
        visible: root.kind === TextEntryView.CharacterKey
        anchors.centerIn: parent
        metrics: root.metrics
        textStyle: UiText.Heading
        color: root.tint
        text: root.character
    }

    Loader {
        active: root.kind !== TextEntryView.CharacterKey
        visible: active
        anchors.centerIn: parent

        sourceComponent: Row {
            spacing: root.metrics.space2

            KeyGlyph {
                visible: root.showsGlyph && name !== "" && root.width >= size + (root.word !== "" ? word.implicitWidth : size) + 3 * root.metrics.space2
                anchors.verticalCenter: parent.verticalCenter
                size: root.metrics.keyIcon
                kind: root.kind
                buttonLabels: root.buttonLabels
                color: root.glyphTint
            }

            Icon {
                visible: root.icon !== ""
                anchors.verticalCenter: parent.verticalCenter
                size: root.metrics.keyIcon
                name: root.icon
                color: root.tint
            }

            UiText {
                id: word

                visible: root.word !== ""
                anchors.verticalCenter: parent.verticalCenter
                metrics: root.metrics
                textStyle: root.kind === TextEntryView.ColonKey ? UiText.Heading : root.metrics.narrow ? UiText.Caption : UiText.Label
                color: root.tint
                text: root.word
            }
        }
    }
}
