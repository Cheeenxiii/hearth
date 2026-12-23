import QtQuick
import Hearth.Design
import Hearth.Shell

// The boundary feedback: a short push in the direction pressed, which springs
// back. A press with no direction (B where there is nowhere to go back to)
// pushes down, like a key that gives way.
Translate {
    id: root

    required property Metrics metrics

    function play(direction) {
        if (Motion.reduced)
            return;
        const distance = metrics.boundaryNudge;
        offset.to = direction === Shell.Up || direction === Shell.Left ? -distance : distance;
        offset.property = direction === Shell.Left || direction === Shell.Right ? "x" : "y";
        root.x = 0;
        root.y = 0;
        push.restart();
    }

    property SequentialAnimation push: SequentialAnimation {
        NumberAnimation {
            id: offset

            target: root
            duration: Tokens.durationFast / 2
            easing.type: Tokens.easingEnter
        }
        SpringAnimation {
            target: root
            properties: "x,y"
            to: 0
            spring: Tokens.nudgeSpring
            damping: Tokens.nudgeDamping
            epsilon: root.metrics.travelEpsilon
        }
    }
}
