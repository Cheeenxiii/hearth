pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What the buttons, the triggers and the sticks of a controller report. Nothing
// here takes focus.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // The shell's `focusedController`.
    required property var controller

    readonly property var buttons: [Controller.DpadUpButton, Controller.DpadDownButton, Controller.DpadLeftButton, Controller.DpadRightButton, Controller.BottomButton, Controller.RightButton, Controller.LeftButton, Controller.TopButton, Controller.L1Button, Controller.R1Button, Controller.L3Button, Controller.R3Button, Controller.StartButton, Controller.SelectButton]

    // A trigger or a stick: its name, how far it is pulled when it is a trigger,
    // and what it reports.
    component AxisRow: Item {
        id: row

        required property string name
        // From 0 to 1; negative for a stick.
        property real share: -1
        required property string value

        width: parent.width
        height: axes.rowHeight

        UiText {
            x: root.metrics.rowPadding
            width: report.x - x - root.metrics.space3
            anchors.verticalCenter: parent.verticalCenter
            metrics: root.metrics
            elide: Text.ElideRight
            text: row.name
        }

        Row {
            id: report

            anchors.right: parent.right
            anchors.rightMargin: root.metrics.rowPadding
            anchors.verticalCenter: parent.verticalCenter

            ProgressBar {
                visible: row.share >= 0
                anchors.verticalCenter: parent.verticalCenter
                width: root.metrics.controlTrack
                metrics: root.metrics
                share: Math.max(0, row.share)
            }

            UiText {
                width: Math.max(implicitWidth, root.metrics.sliderValueWidth)
                metrics: root.metrics
                color: Tokens.textSecondary
                horizontalAlignment: Text.AlignRight
                font.features: {
                    "tnum": 1
                }
                text: row.value
            }
        }
    }

    UiText {
        id: heading

        x: root.metrics.rowPadding
        width: parent.width - 2 * x
        metrics: root.metrics
        textStyle: UiText.Heading
        elide: Text.ElideRight
        visible: !root.metrics.narrow
        text: Strings.testButtons
    }

    UiText {
        id: tested

        x: root.metrics.rowPadding
        anchors.top: root.metrics.narrow ? parent.top : heading.bottom
        width: parent.width - 2 * x
        metrics: root.metrics
        textStyle: UiText.Caption
        color: Tokens.textSecondary
        elide: Text.ElideRight
        text: [Strings.controllerNumber(root.controller.player ?? 0), Strings.connectedController(root.controller)].join(" · ")
    }

    Flow {
        id: strip

        x: root.metrics.rowPadding
        anchors.top: tested.bottom
        anchors.topMargin: root.metrics.space3
        width: parent.width - 2 * x
        spacing: root.metrics.space2

        Repeater {
            model: root.buttons

            delegate: Rectangle {
                id: button

                required property int modelData
                readonly property bool lit: root.shell.testHeld.includes(modelData)

                width: root.metrics.testGlyph + 2 * root.metrics.testGlyphRoom
                height: width
                radius: root.metrics.radiusMedium
                color: lit ? Tokens.focusFill : Tokens.bgElevated

                ControllerGlyph {
                    anchors.centerIn: parent
                    place: button.modelData
                    buttonLabels: root.controller.labels ?? Controller.Position
                    size: root.metrics.testGlyph
                    color: button.lit ? Tokens.textOnFocus : Tokens.textSecondary
                }
            }
        }
    }

    Column {
        id: axes

        // They share the height left when it is short.
        readonly property real rowHeight: Math.min(root.metrics.rowHeight, (description.y - root.metrics.space2 - y) / 4)

        anchors.top: strip.bottom
        anchors.topMargin: root.metrics.space3
        width: parent.width

        Repeater {
            model: ["L2", "R2"]

            delegate: AxisRow {
                required property int index
                required property string modelData
                readonly property int percent: root.shell.testAxes[4 + index]

                name: modelData
                share: percent / 100
                value: Strings.percent(percent)
            }
        }

        Repeater {
            model: [qsTr("Left stick"), qsTr("Right stick")]

            delegate: AxisRow {
                required property int index
                required property string modelData

                name: modelData
                //: Where a stick of the controller is: %1 across and %2 up, from
                //: -100 to 100.
                value: qsTr("X %L1 · Y %L2").arg(root.shell.testAxes[2 * index]).arg(root.shell.testAxes[2 * index + 1])
            }
        }
    }

    UiText {
        id: description

        x: root.metrics.rowPadding
        anchors.bottom: parent.bottom
        width: Math.min(root.metrics.readingWidth, parent.width - 2 * x)
        metrics: root.metrics
        color: Tokens.textSecondary
        wrapMode: Text.Wrap
        text: qsTr("Press the buttons and move the sticks.")
    }
}
