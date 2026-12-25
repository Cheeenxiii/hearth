import QtQuick
import Hearth.Design
import Hearth.SelfTest

// Asks for one button or stick, drawn as printed on the controller.
Column {
    id: root

    required property SelfTestController controller
    required property Metrics metrics

    readonly property bool stick: controller.screen === SelfTest.TurnStick
    readonly property int place: stick ? (controller.rightStick ? Controller.R3Button : Controller.L3Button) : controller.control

    spacing: metrics.space5

    ControllerGlyph {
        anchors.horizontalCenter: parent.horizontalCenter
        place: root.place
        buttonLabels: root.controller.buttonLabels
        size: root.metrics.dialogArt
        color: Tokens.textPrimary
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        textStyle: UiText.Title
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        text: {
            if (root.stick)
                return root.controller.rightStick ? qsTr("Push the right stick up, then turn it clockwise all the way around") : qsTr("Push the left stick up, then turn it clockwise all the way around");
            if (root.place === Controller.L3Button)
                return qsTr("Press the left stick in");
            if (root.place === Controller.R3Button)
                return qsTr("Press the right stick in");
            return qsTr("Press this button");
        }
    }

    UiText {
        width: parent.width
        metrics: root.metrics
        color: Tokens.textSecondary
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        text: {
            if (root.controller.again)
                return root.stick ? qsTr("The stick went another way. Let it go, then start again.") : qsTr("Another button answered. Press this one.");
            //: %1 is the number of this button or stick, %2 how many there are.
            return qsTr("%1 of %2. If your controller doesn't have it, wait.").arg(root.controller.step).arg(root.controller.steps);
        }
    }
}
