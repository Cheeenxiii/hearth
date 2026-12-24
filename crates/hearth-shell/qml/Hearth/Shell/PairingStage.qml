pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Pairs a controller, a keyboard or headphones over Bluetooth: how to be found, then the
// devices found and what happens to them.
StageTemplate {
    id: root

    // Whether the focused device is drawn focused.
    required property bool showsFocus

    // Whether it pairs headphones, which Sound does.
    readonly property bool headphones: shell.settingsSection === Shell.SoundSection
    readonly property bool searches: ![Shell.BluetoothBlocked, Shell.CannotSearchDevices].includes(shell.pairingHint)
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        return shell.foundFocus < 0 ? [back] : [back,
            {
                button: HintBar.Accept,
                label: qsTr("Choose")
            }
        ];
    }
    readonly property string hint: {
        switch (shell.pairingHint) {
        case Shell.NoDeviceFound:
            return headphones ? qsTr("No headphones found yet. Put them in pairing mode, near the console.") : qsTr("No controller found yet. Hold the pairing button until the light flashes quickly.");
        case Shell.TryDeviceAgain:
            return qsTr("Put it in pairing mode again, then choose it.");
        case Shell.BluetoothBlocked:
            return qsTr("Bluetooth is turned off by a switch on this device.");
        case Shell.CannotSearchDevices:
            return headphones ? qsTr("The console can't search for headphones right now.") : qsTr("The console can't search for controllers right now.");
        default:
            return qsTr("Searching…");
        }
    }

    function value(state) {
        switch (state) {
        case Shell.ConnectingDevice:
            return Strings.connecting;
        case Shell.FailedDevice:
            return qsTr("Couldn't connect");
        case Shell.WaitingDevice:
            return Strings.waitForDevice;
        default:
            return "";
        }
    }

    title: headphones ? Strings.pairHeadphones : Strings.pairController
    body: headphones ? qsTr("Put the headphones in pairing mode.") : qsTr("Hold the controller's pairing button until its light flashes quickly.")

    Item {
        width: parent.width
        height: parent.height

        UiText {
            id: header

            x: root.metrics.rowPadding
            metrics: root.metrics
            textStyle: UiText.Caption
            color: Tokens.textTertiary
            text: root.headphones ? qsTr("Headphones found") : qsTr("Controllers found")
        }

        RowList {
            id: devices

            anchors.top: header.bottom
            anchors.topMargin: root.metrics.space2
            width: parent.width
            height: Math.min(contentHeight, parent.height - y - status.height - status.anchors.topMargin)
            metrics: root.metrics
            focusIndex: root.shell.foundFocus

            Repeater {
                model: root.shell.foundDevices

                delegate: MenuRow {
                    required property int index
                    required property var modelData

                    y: devices.places[index]?.top ?? 0
                    width: devices.width
                    metrics: root.metrics
                    icon: Strings.deviceIcon(modelData)
                    text: modelData.name
                    textElide: Text.ElideRight
                    value: root.value(modelData.state)
                    cycles: false
                    held: modelData.state === Shell.ConnectingDevice || modelData.state === Shell.WaitingDevice
                    focused: index === root.shell.foundFocus && root.showsFocus
                }
            }
        }

        Row {
            id: status

            x: root.metrics.rowPadding
            anchors.top: devices.bottom
            anchors.topMargin: root.metrics.space3
            width: parent.width - 2 * x
            spacing: root.metrics.iconGap

            Spinner {
                id: spinner

                visible: root.searches
                metrics: root.metrics
                size: root.metrics.iconRow
                color: Tokens.textTertiary
            }

            UiText {
                // Its first line is level with the spinner.
                topPadding: (spinner.height - root.metrics.bodyLine) / 2
                width: parent.width - (root.searches ? spinner.width + parent.spacing : 0)
                metrics: root.metrics
                color: Tokens.textTertiary
                wrapMode: Text.Wrap
                text: root.hint
            }
        }
    }
}
