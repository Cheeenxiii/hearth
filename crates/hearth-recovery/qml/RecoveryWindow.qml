import QtQuick
import Hearth.Design
import Hearth.Recovery

// The window of an output: the failure screen on the primary one, and the boot
// scene on the others, as on every output once the console restarts or powers
// off.
Rectangle {
    id: root

    required property RecoveryController controller
    required property bool primary

    color: Tokens.bgBase

    Metrics {
        id: metrics

        viewHeight: root.height
        uiScale: 1
    }

    FailureScreen {
        anchors.fill: parent
        visible: root.primary && bootScene.opacity < 1
        controller: root.controller
        metrics: metrics
    }

    BootScene {
        id: bootScene

        anchors.fill: parent
        metrics: metrics
        opacity: root.controller.shuttingDown || !root.primary ? 1 : 0
        visible: opacity > 0

        CrossFade on opacity {}
    }

    Connections {
        target: root.controller

        function onElementPressed() {
            Motion.pressed();
        }
    }
}
