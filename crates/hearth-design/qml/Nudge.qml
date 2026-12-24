import QtQuick
import Hearth.Design

// The boundary feedback: a short push in the direction pressed, which springs
// back. A press with no direction (B where there is nowhere to go back to)
// pushes down, like a key that gives way.
Translate {
    id: root

    required property Metrics metrics

    // `direction` is a Controller.Direction.
    function play(direction) {
        if (Motion.reduced)
            return;
        const distance = metrics.boundaryNudge;
        offset.to = direction === Controller.Up || direction === Controller.Left ? -distance : distance;
        offset.property = direction === Controller.Left || direction === Controller.Right ? "x" : "y";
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
            property: offset.property
            // In a group, it would start from the value before the push.
            from: offset.to
            to: 0
            spring: Tokens.nudgeSpring
            damping: Tokens.nudgeDamping
            epsilon: root.metrics.travelEpsilon
        }
    }
}
