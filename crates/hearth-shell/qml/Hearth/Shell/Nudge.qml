import QtQuick
import Hearth.Design
import Hearth.Shell

// The boundary feedback: a short push in the direction pressed, and back.
// A press with no direction (B where there is nowhere to go back to) pushes
// down, like a key that gives way.
Translate {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether what moves has the focus, and its edges answer.
    required property bool active

    function play(direction) {
        const distance = metrics.boundaryNudge;
        offset.to = direction === Shell.Up || direction === Shell.Left ? -distance : distance;
        offset.property = direction === Shell.Left || direction === Shell.Right ? "x" : "y";
        root.x = 0;
        root.y = 0;
        push.restart();
    }

    property Connections presses: Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            root.play(direction);
        }
    }

    property SequentialAnimation push: SequentialAnimation {
        NumberAnimation {
            id: offset

            target: root
            duration: Tokens.durationFast / 2
            easing.type: Tokens.easingExit
        }
        NumberAnimation {
            target: root
            properties: "x,y"
            to: 0
            duration: Tokens.durationFast / 2
            easing.type: Tokens.easingEnter
        }
    }
}
