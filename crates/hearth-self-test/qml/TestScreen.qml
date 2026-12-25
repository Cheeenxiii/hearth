import QtQuick
import Hearth.Design
import Hearth.SelfTest

// The tests of the machine, one at a time (ADR 0061). Each says what to do, and
// how long it waits before the next one.
Item {
    id: root

    required property SelfTestController controller
    required property Metrics metrics

    readonly property int screen: controller.screen
    readonly property bool asksPicture: screen === SelfTest.Picture
    readonly property bool asksControl: screen === SelfTest.PressControl || screen === SelfTest.TurnStick

    // The questions that the player answers with the buttons of the card.
    readonly property bool asksSound: screen === SelfTest.Sound
    readonly property bool asks: asksPicture || asksSound || screen === SelfTest.Vibration
    readonly property list<string> answers: !asksSound ? [qsTr("Yes"), qsTr("No")] : [
        //: The side on which a sound is heard.
        qsTr("Left"),
        //: Both sides, on which a sound is heard.
        qsTr("Both"),
        //: The side on which a sound is heard.
        qsTr("Right"),
        //: Neither side: no sound is heard.
        qsTr("Neither")
    ]
    //: %1 is the number of this sound, %2 how many there are.
    readonly property string soundText: qsTr("Sound %1 of %2. It plays again every few seconds.").arg(controller.step).arg(controller.steps)
    readonly property string question: {
        if (asksPicture)
            return qsTr("Is the picture right?");
        return asksSound ? qsTr("On which side do you hear the sound?") : qsTr("Does the controller vibrate?");
    }
    readonly property string explanation: {
        if (asksPicture)
            return qsTr("A white line runs along all four edges. Behind this question are red, green and blue, from left to right. Below them, white turns to black.");
        return asksSound ? soundText : qsTr("It should vibrate again every few seconds.");
    }
    readonly property string acceptLabel: {
        switch (screen) {
        case SelfTest.Picture:
        case SelfTest.Sound:
        case SelfTest.Vibration:
            return answers[controller.answer] ?? "";
        case SelfTest.End:
            return qsTr("Start Hearth");
        default:
            return qsTr("Start");
        }
    }

    TestPattern {
        anchors.fill: parent
        visible: root.asksPicture
        metrics: root.metrics
    }

    DialogCard {
        anchors.centerIn: parent
        visible: root.asks
        shown: root.asks
        // Four answers need more room than two.
        width: root.asksSound ? root.metrics.bootMessageWidth : root.metrics.dialogWidth
        metrics: root.metrics
        transform: Nudge {
            id: cardNudge

            metrics: root.metrics
        }

        Column {
            width: parent.width
            spacing: root.metrics.space3

            UiText {
                width: parent.width
                metrics: root.metrics
                textStyle: UiText.Title
                wrapMode: Text.Wrap
                text: root.question
            }

            UiText {
                width: parent.width
                metrics: root.metrics
                color: Tokens.textSecondary
                wrapMode: Text.Wrap
                text: root.explanation
            }

            Countdown {
                width: parent.width
                controller: root.controller
                metrics: root.metrics
            }
        }

        DialogButtons {
            width: parent.width
            metrics: root.metrics
            labels: root.answers
            focusIndex: root.controller.answer
        }
    }

    Column {
        anchors.centerIn: parent
        width: Math.min(root.metrics.bootMessageWidth, parent.width - 2 * root.metrics.marginX)
        visible: !root.asks && root.screen !== SelfTest.Leaving
        spacing: root.metrics.space5

        ControlPrompt {
            width: parent.width
            visible: root.asksControl
            controller: root.controller
            metrics: root.metrics
        }

        UiText {
            width: parent.width
            visible: !root.asksControl
            metrics: root.metrics
            textStyle: UiText.Title
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: {
                switch (root.screen) {
                case SelfTest.NoController:
                    return qsTr("Connect a controller");
                case SelfTest.End:
                    return qsTr("The tests are over");
                default:
                    return qsTr("Test this machine");
                }
            }
        }

        UiText {
            width: parent.width
            visible: !root.asksControl
            metrics: root.metrics
            color: Tokens.textSecondary
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            text: {
                switch (root.screen) {
                case SelfTest.NoController:
                    return root.controller.anyConnected ? qsTr("Or press a button on the one to test.") : qsTr("Its buttons are tested next.");
                case SelfTest.End:
                    if (root.controller.notPassed === 0)
                        return qsTr("The picture, the sound and the controller work. Hearth starts now. Once the machine is off, the report can be read on the drive.");
                    //: %1 is how many of them.
                    return qsTr("Tests that didn't pass: %1. Hearth starts now. Once the machine is off, the report can be read on the drive.").arg(root.controller.notPassed);
                default:
                    return qsTr("A few questions check the picture, the sound and the controller. The answers are written on the drive. Nothing on this machine is changed.");
                }
            }
        }

        Countdown {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            controller: root.controller
            metrics: root.metrics
        }

        transform: Nudge {
            id: nudge

            metrics: root.metrics
        }
    }

    HintBar {
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        visible: root.screen === SelfTest.Welcome || root.asks || root.screen === SelfTest.End
        metrics: root.metrics
        buttonLabels: root.controller.buttonLabels
        confirmsRight: root.controller.confirmsRight
        hints: [
            {
                button: HintBar.Accept,
                label: root.acceptLabel
            }
        ]
    }

    Connections {
        target: root.controller

        function onBoundaryReached(direction) {
            (root.asks ? cardNudge : nudge).play(direction);
        }
    }
}
