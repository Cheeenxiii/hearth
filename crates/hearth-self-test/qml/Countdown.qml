import QtQuick
import Hearth.Design
import Hearth.SelfTest

// How long a test waits before the next one.
UiText {
    required property SelfTestController controller

    textStyle: UiText.Caption
    color: Tokens.textTertiary
    //: %1 is a number of seconds.
    text: qsTr("Goes on by itself in %1 s").arg(controller.secondsLeft)
}
