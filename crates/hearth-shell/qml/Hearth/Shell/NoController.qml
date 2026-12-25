import QtQuick
import Hearth.Design
import Hearth.Shell

// What the console waits for while nothing drives it, over any screen: a
// dialog without a button. The compositor dims what is under it; the window
// is transparent elsewhere.
Item {
    id: root

    required property ShellController shell
    // Of the panel it is on, in millimetres; 0 on an external screen.
    property real panelHeight: Panels.height(Screen.name, shell.builtInPanels)
    // Set by the host when it maps the window, and cleared when the layer
    // must go; it then fades out and `dismissed` follows.
    property bool mapped: false
    // How dark the compositor makes the outputs under the window.
    readonly property real dim: Tokens.scrim.a
    readonly property int prompt: shell.controllerPrompt
    readonly property string name: shell.promptedController

    signal dismissed

    function title() {
        switch (prompt) {
        case Shell.ConnectingController:
            //: %1 is the name of a controller.
            return qsTr("Connecting %1").arg(name);
        case Shell.PressController:
            //: %1 is the name of a controller, just paired.
            return name !== "" ? qsTr("Press a button on %1").arg(name) : qsTr("Press a button on your controller");
        case Shell.ControllerFailed:
            //: %1 is the name of a controller.
            return qsTr("Couldn't connect %1").arg(name);
        default:
            return qsTr("No controller");
        }
    }

    function body() {
        switch (prompt) {
        case Shell.ConnectingController:
            return qsTr("Keep the controller near the console.");
        case Shell.PressController:
            return qsTr("Any button starts using this controller.");
        case Shell.ControllerFailed:
            return qsTr("Hold its pairing button again until its light flashes quickly, or connect it with a cable.");
        case Shell.SearchingController:
            return qsTr("Turn on your controller or connect one with a cable. To add a wireless one, hold its pairing button until its light flashes quickly.");
        default:
            return qsTr("Connect a controller with a cable.");
        }
    }

    Metrics {
        id: metrics

        viewWidth: root.width
        viewHeight: root.height
        panelHeight: root.panelHeight
        uiScale: root.shell.uiScale
    }

    FirstFinger {
        shell: root.shell
    }

    TapHandler {
        // However long it stays.
        longPressThreshold: 0
        acceptedDevices: PointerDevice.TouchScreen
        enabled: root.shell.touchDismisses
        onTapped: point => root.shell.touchDismissed(point.id)
    }

    DialogCard {
        anchors.centerIn: parent
        opacity: root.mapped ? 1 : 0
        metrics: metrics
        shown: root.mapped

        Column {
            width: parent.width
            spacing: metrics.space3

            UiText {
                width: parent.width
                metrics: metrics
                textStyle: UiText.Title
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
                text: root.title()
            }

            UiText {
                width: parent.width
                metrics: metrics
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                text: root.body()
            }
        }

        Row {
            visible: root.prompt === Shell.SearchingController || root.prompt === Shell.ConnectingController
            spacing: metrics.space3

            Spinner {
                metrics: metrics
            }

            UiText {
                visible: root.prompt === Shell.SearchingController
                anchors.verticalCenter: parent.verticalCenter
                metrics: metrics
                color: Tokens.textTertiary
                text: qsTr("Searching…")
            }
        }

        UiText {
            visible: root.shell.touchDismisses
            width: parent.width
            metrics: metrics
            color: Tokens.textTertiary
            wrapMode: Text.Wrap
            //: Closes the message of a missing controller.
            text: qsTr("Tap to close.")
        }

        Behavior on opacity {
            SequentialAnimation {
                NumberAnimation {
                    duration: Tokens.durationBase
                    easing.type: root.mapped ? Tokens.easingEnter : Tokens.easingExit
                }
                ScriptAction {
                    script: {
                        if (!root.mapped)
                            root.dismissed();
                    }
                }
            }
        }
    }

    CriticalBattery {
        shell: root.shell
        metrics: metrics
        here: root.shell.noControllerOpen
    }
}
