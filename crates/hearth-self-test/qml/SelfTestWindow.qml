import QtQuick
import Hearth.Design
import Hearth.SelfTest

// The window of an output: the tests on the primary one, and the boot scene on
// the others, as on every output before the shell takes over.
Rectangle {
    id: root

    required property SelfTestController controller
    required property bool primary

    color: Tokens.bgBase

    Metrics {
        id: metrics

        viewHeight: root.height
        uiScale: 1
    }

    TestScreen {
        anchors.fill: parent
        visible: root.primary && bootScene.opacity < 1
        controller: root.controller
        metrics: metrics
    }

    BootScene {
        id: bootScene

        anchors.fill: parent
        metrics: metrics
        opacity: root.controller.screen === SelfTest.Leaving || !root.primary ? 1 : 0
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
