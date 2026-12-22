import QtQuick
import Hearth.Design
import Hearth.Shell

// A centred card over a scrim; the content is a column inside its padding.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property bool shown
    // Whether the dialog is the topmost layer, which has the focus.
    required property bool active
    required property var hints
    // Width of the panel the dialog opens over, if any, on the right or on
    // the left: the dialog centres on the part of the output beside it, or on
    // the whole output when that part is too narrow.
    property real panelWidth: 0
    property bool panelAtLeft: false
    readonly property bool fitsBesidePanel: width - panelWidth >= metrics.dialogWidth + 2 * metrics.space4
    default property alias content: column.data

    anchors.fill: parent
    enabled: shown
    opacity: shown ? 1 : 0
    visible: opacity > 0

    Behavior on opacity {
        NumberAnimation {
            duration: Tokens.durationBase
            easing.type: root.shown ? Tokens.easingEnter : Tokens.easingExit
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Tokens.scrim
    }

    Rectangle {
        anchors.centerIn: parent
        // Kept while the dialog fades out after its panel has closed.
        Binding on anchors.horizontalCenterOffset {
            when: root.shown
            value: root.fitsBesidePanel ? (root.panelAtLeft ? 1 : -1) * root.panelWidth / 2 : 0
            restoreMode: Binding.RestoreNone
        }

        width: root.metrics.dialogWidth
        height: column.implicitHeight + 2 * root.metrics.space6
        radius: root.metrics.radiusDialog
        color: Tokens.bgElevated
        scale: root.shown || Motion.reduced ? 1 : Tokens.dialogScale
        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }

        Behavior on scale {
            enabled: !Motion.reduced

            SpringAnimation {
                spring: Tokens.liftSpring
                damping: Tokens.liftDamping
                epsilon: Tokens.liftEpsilon
            }
        }

        Column {
            id: column

            anchors.fill: parent
            anchors.margins: root.metrics.space6
            spacing: root.metrics.space5
        }
    }

    HintBar {
        visible: root.active
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        metrics: root.metrics
        buttonLabels: root.shell.buttonLabels
        hints: root.hints
    }

    Connections {
        target: root.shell
        enabled: root.shown && root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
