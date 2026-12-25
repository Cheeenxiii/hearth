import QtQuick
import Hearth.Design

// The size of an element that answers the player: grown while it has the
// focus, larger still while the game it launched takes the screen, and pushed
// in for a moment when it is pressed. The spring turns back from wherever it
// is, so nothing waits for it.
Scale {
    id: root

    required property Item target
    required property bool focused
    property bool launched: false
    property real focusScale: 1
    property real pressScale: Tokens.pressScale
    property bool pressed: false
    // Whether a finger is on it.
    property bool touched: false
    readonly property real rest: launched ? Tokens.launchScale : focused ? focusScale : 1
    property real level: Motion.reduced ? 1 : pressed || touched && Motion.touched ? rest * pressScale : rest

    origin.x: target.width / 2
    origin.y: target.height / 2
    xScale: level
    yScale: level

    Behavior on level {
        enabled: !Motion.reduced

        SpringAnimation {
            spring: Tokens.liftSpring
            damping: Tokens.liftDamping
            epsilon: Tokens.liftEpsilon
        }
    }

    property Timer release: Timer {
        interval: Tokens.pressTime
        onTriggered: root.pressed = false
    }

    property Connections presses: Connections {
        target: Motion

        function onPressed() {
            // A page or a dialog that is hidden, or on its way out, keeps
            // its focus.
            if (root.focused && root.target.visible && root.target.enabled) {
                root.pressed = true;
                root.release.restart();
            }
        }
    }
}
