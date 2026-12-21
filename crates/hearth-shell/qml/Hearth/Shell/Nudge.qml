import QtQuick
import Hearth.Design
import Hearth.Shell

// The boundary feedback: a short push in the direction pressed, and back.
Translate {
    id: root

    required property Metrics metrics

    function play(direction) {
        const distance = metrics.boundaryNudge;
        offset.to = direction === Shell.Up || direction === Shell.Left ? -distance : distance;
        offset.property = direction === Shell.Up || direction === Shell.Down ? "y" : "x";
        root.x = 0;
        root.y = 0;
        push.restart();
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
