import QtQuick
import Hearth.Design
import Hearth.Shell

// What fills the screen while it is watched: the content alone, then, at a
// press, its name, a line about it and the hints over a fade
// (`docs/design/templates.md`, T12).
Rectangle {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property string title
    required property string detail
    required property bool showsControls
    property alias hints: hintBar.hints
    // Whether the player has the focus, and its edges answer.
    property bool active: false
    default property alias content: content.data

    color: Tokens.bgBase

    Item {
        id: content

        anchors.fill: parent
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }
    }

    Item {
        anchors.fill: parent
        opacity: root.showsControls ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            id: fade

            NumberAnimation {
                duration: fade.targetValue > 0 ? Tokens.durationBase : Tokens.durationSlow
                easing.type: fade.targetValue > 0 ? Tokens.easingEnter : Tokens.easingExit
            }
        }

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: root.metrics.playerFade
            gradient: Gradient {
                GradientStop {
                    position: 0
                    color: Qt.alpha(Tokens.bgBase, 0)
                }
                GradientStop {
                    position: 0.75
                    color: Qt.alpha(Tokens.bgBase, Tokens.playerFadeLevel)
                }
                GradientStop {
                    position: 1
                    color: Tokens.bgBase
                }
            }
        }

        Column {
            x: root.metrics.marginX
            anchors.bottom: parent.bottom
            anchors.bottomMargin: root.metrics.marginBottom
            width: hintBar.x - root.metrics.space5 - x

            UiText {
                visible: text !== ""
                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Heading
                elide: Text.ElideRight
                text: root.title
            }

            UiText {
                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Label
                color: Tokens.textSecondary
                elide: Text.ElideRight
                text: root.detail
            }
        }

        HintBar {
            id: hintBar

            anchors.right: parent.right
            anchors.rightMargin: root.metrics.marginX
            metrics: root.metrics
            buttonLabels: root.shell.buttonLabels
            confirmsRight: root.shell.confirmsRight
        }
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
