import QtQuick
import Hearth.Design
import Hearth.Shell

// A single subject: its title and text on the left, what acts on it on the
// right, both centred between the status bar and the hints
// (`docs/design/templates.md`, T4).
Item {
    id: root

    required property Metrics metrics
    required property ShellController shell
    // Whether the screen has the focus, and its edges answer.
    property bool active: false
    // A Phosphor name, over the title of an empty state or of a failure.
    property string icon: ""
    required property string title
    // For a title that is a name, which can be longer than the band is high.
    property alias titleLines: title.maximumLineCount
    property string body: ""
    // What the body adds, when something must be put right.
    property string warning: ""
    // The glyph, large, of the button that the body asks to press.
    property string glyph: ""
    // The label of the only button of a screen without a control column.
    property string action: ""
    property bool actionFocused: false
    // The step of a sequence of three, from 1; 0 outside one.
    property int step: 0
    default property alias control: control.data

    readonly property real controlX: width / 2 + metrics.stageControlOffset
    // Room is left for the scroll indicator beside a list.
    readonly property real controlWidth: Math.min(metrics.stageControlWidth, width - metrics.marginX - metrics.space4 - metrics.scrollIndicatorWidth - controlX)

    Item {
        id: band

        y: root.metrics.contentTop
        width: parent.width
        height: root.metrics.contentBottom - y
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }

        Column {
            x: root.metrics.marginX
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(root.metrics.stageTextWidth, root.width / 2 - x)
            spacing: root.metrics.space3

            Icon {
                visible: root.icon !== ""
                size: root.metrics.emptyStateIcon
                name: root.icon
                color: Tokens.textSecondary
            }

            UiText {
                id: title

                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Display
                wrapMode: Text.Wrap
                elide: Text.ElideRight
                text: root.title
            }

            UiText {
                visible: text !== ""
                width: parent.width
                metrics: root.metrics
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                text: root.body
            }

            Row {
                visible: root.warning !== ""
                width: parent.width
                spacing: root.metrics.space3

                Icon {
                    id: warningIcon

                    size: root.metrics.iconSize
                    name: "warning"
                    color: Tokens.warning
                }

                UiText {
                    // Its first line is level with the icon.
                    topPadding: (warningIcon.height - root.metrics.bodyLine) / 2
                    width: parent.width - warningIcon.width - parent.spacing
                    metrics: root.metrics
                    color: Tokens.warning
                    wrapMode: Text.Wrap
                    text: root.warning
                }
            }

            ButtonGlyph {
                visible: root.glyph !== ""
                name: root.glyph
                size: 2 * root.metrics.glyphSize
                color: Tokens.textPrimary
            }

            Item {
                visible: root.action !== ""
                width: parent.width
                height: root.metrics.space6 - parent.spacing + button.height

                PillButton {
                    id: button

                    anchors.bottom: parent.bottom
                    minWidth: root.metrics.buttonStackWidth
                    width: Math.min(implicitWidth, parent.width)
                    metrics: root.metrics
                    focused: root.actionFocused
                    text: root.action
                }
            }
        }

        Item {
            id: control

            x: root.controlX
            width: root.controlWidth
            height: parent.height
        }
    }

    StepDots {
        visible: root.step > 0
        x: root.metrics.marginX
        anchors.bottom: parent.bottom
        anchors.bottomMargin: root.metrics.marginBottom + (root.metrics.labelLine - height) / 2
        metrics: root.metrics
        step: root.step
        steps: 3
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
