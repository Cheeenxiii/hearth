pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Pairs a controller or a keyboard over Bluetooth: how to be found, then the
// devices found and what happens to them.
StageTemplate {
    id: root

    // Whether the focused device is drawn focused.
    required property bool showsFocus

    readonly property bool searches: ![Shell.BluetoothBlocked, Shell.CannotSearchDevices].includes(shell.pairingHint)
    readonly property var focusedDevice: shell.foundDevices[shell.foundFocus] ?? null
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        if (![Shell.ReadyDevice, Shell.FailedDevice].includes(focusedDevice?.state))
            return [back];
        return [back,
            {
                button: HintBar.Accept,
                label: Strings.pair
            }
        ];
    }
    readonly property string hint: {
        switch (shell.pairingHint) {
        case Shell.NoDeviceFound:
            return qsTr("No controller found yet. Hold the pairing button until the light flashes quickly.");
        case Shell.TryDeviceAgain:
            return qsTr("Put it in pairing mode again, then choose it.");
        case Shell.BluetoothBlocked:
            return qsTr("Bluetooth is turned off by a switch on this device.");
        case Shell.CannotSearchDevices:
            return qsTr("The console can't search for controllers right now.");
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
        default:
            return "";
        }
    }

    title: qsTr("Pair a controller")
    body: qsTr("Hold the controller's pairing button until its light flashes quickly.")

    Item {
        width: parent.width
        height: parent.height

        UiText {
            id: header

            x: root.metrics.rowPadding
            metrics: root.metrics
            textStyle: UiText.Caption
            color: Tokens.textTertiary
            text: qsTr("Controllers found")
        }

        RowList {
            id: devices

            anchors.top: header.bottom
            anchors.topMargin: root.metrics.space2
            width: parent.width
            height: Math.min(contentHeight, parent.height - y - status.height - status.anchors.topMargin)
            metrics: root.metrics
            shell: root.shell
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
                    held: modelData.state === Shell.WaitingDevice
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

                visible: root.searches && root.enabled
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
