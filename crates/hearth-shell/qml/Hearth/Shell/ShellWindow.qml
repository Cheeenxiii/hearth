pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The window of an output: home on the primary one, the companion on
// another. The boot scene covers it until the first screen is ready, and once
// the console restarts or powers off.
Rectangle {
    id: root

    required property ShellController shell
    // Of the panel it is on, in millimetres; 0 on an external screen.
    property real panelHeight: Panels.height(Screen.name, shell.builtInPanels)
    // Whether the output is the primary one.
    required property bool primary
    // Set by the host once the library is open, outside the change that tells
    // it: the content reports its layout to the shell as it loads.
    property bool open: false
    // Whether the content has loaded all it first shows.
    property bool ready: false
    readonly property bool contentReady: (content.item as WindowContent)?.ready ?? false
    // Set by the host once the content can show without a wait.
    property bool prepared: false
    // Whether the window has shown a frame.
    property bool shown: false
    readonly property bool revealed: bootScene.opacity < 1
    readonly property bool shuttingDown: shell.screen === Shell.ShuttingDown
    readonly property bool covered: shuttingDown && !revealed
    // How far a finger moves before it scrolls, which the host sets.
    readonly property int touchSlop: primary ? metrics.touchSlop : 0

    color: Tokens.bgBase
    onContentReadyChanged: if (contentReady)
        ready = true

    Metrics {
        id: metrics

        viewWidth: root.width
        viewHeight: root.height
        panelHeight: root.panelHeight
        uiScale: root.shell.uiScale
    }

    Component {
        id: homeScreen

        HomeScreen {
            shell: root.shell
        }
    }

    Component {
        id: companion

        Companion {
            shell: root.shell
        }
    }

    Loader {
        id: content

        anchors.fill: parent
        active: root.open
        sourceComponent: root.primary ? homeScreen : companion
    }

    BootScene {
        id: bootScene

        anchors.fill: parent
        metrics: metrics
        opacity: root.shell.screen === Shell.Starting || root.shuttingDown || !root.prepared ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            // A first screen ready for the first frame shows at once.
            enabled: root.shown

            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    Connections {
        target: root.Window.window
        enabled: !root.shown

        function onAfterAnimating() {
            root.shown = true;
        }
    }
}
