import QtQuick
import Hearth.Design

// A centred card over a scrim, with its hints; the content is a column inside
// the padding of the card.
Item {
    id: root

    required property Metrics metrics
    // The Controller.ButtonLabels of the hints.
    required property int buttonLabels
    // As HintBar.confirmsRight.
    property bool confirmsRight: false
    required property bool shown
    // Whether the dialog is the topmost layer, which has the focus.
    required property bool active
    required property var hints
    // Width of the panel the dialog opens over, if any, on the right or on
    // the left: the dialog centres on the part of the output beside it, or on
    // the whole output when that part is too narrow.
    property real panelWidth: 0
    property bool panelAtLeft: false
    readonly property bool fitsBesidePanel: width - panelWidth >= cardWidth + 2 * metrics.space4
    property real cardWidth: metrics.dialogWidth
    // Between the parts of the content.
    property alias spacing: card.spacing
    // The content that fits above the hint bar.
    readonly property real maxContentHeight: (metrics.narrow ? metrics.contentBottom - metrics.marginTop : 2 * (metrics.contentBottom - height / 2)) - 2 * metrics.dialogPadding
    // Whether a finger can tap the hint of back.
    property bool takesTouch: false
    default property alias content: card.content

    signal backTapped(int finger)

    // Answers a press that had nowhere to go, in a Controller.Direction.
    function nudge(direction) {
        push.play(direction);
    }

    anchors.fill: parent
    enabled: shown
    opacity: shown ? 1 : 0
    visible: opacity > 0
    // It leaves as it was, whatever its focus and its content have become.
    layer.enabled: visible
    layer.live: shown

    Behavior on opacity {
        id: fade

        NumberAnimation {
            duration: fade.targetValue > 0 ? Tokens.durationBase : Tokens.durationLeave
            easing.type: fade.targetValue > 0 ? Tokens.easingEnter : Tokens.easingExit
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Tokens.scrim
    }

    DialogCard {
        id: card

        anchors.centerIn: parent
        // Between the edge and the hints, where the hints would be covered.
        anchors.verticalCenterOffset: root.metrics.narrow ? (root.metrics.marginTop + root.metrics.contentBottom - root.height) / 2 : 0
        anchors.horizontalCenterOffset: root.fitsBesidePanel ? (root.panelAtLeft ? 1 : -1) * root.panelWidth / 2 : 0
        width: root.cardWidth
        metrics: root.metrics
        shown: root.shown
        transform: Nudge {
            id: push

            metrics: root.metrics
        }
    }

    HintBar {
        visible: root.active
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        metrics: root.metrics
        buttonLabels: root.buttonLabels
        confirmsRight: root.confirmsRight
        hints: root.hints
        takesTouch: root.takesTouch && root.active
        onBackTapped: finger => root.backTapped(finger)
    }
}
