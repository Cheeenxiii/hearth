import QtQuick
import Hearth.Design
import Hearth.Shell

Item {
    id: root

    property int failures: 0
    property int step: 0
    // The least and the most that the lift reached in the step, and the
    // furthest that the nudge went.
    property real least: 0
    property real most: 0
    property real furthest: 0

    // What is done, then what holds once it has settled.
    readonly property var steps: [
        {
            act: () => element.focused = true,
            holds: () => settledAt(Tokens.tileFocusScale) && most > Tokens.tileFocusScale + 0.001
        },
        {
            act: () => Motion.pressed(),
            holds: () => settledAt(Tokens.tileFocusScale) && least < 1.02
        },
        {
            act: () => element.launched = true,
            holds: () => settledAt(Tokens.launchScale)
        },
        {
            act: () => {
                element.launched = false;
                element.focused = false;
            },
            holds: () => settledAt(1)
        },
        {
            act: () => Motion.pressed(),
            holds: () => least === 1 && most === 1
        },
        {
            act: () => nudge.play(Controller.Right),
            holds: () => nudge.x === 0 && nudge.y === 0 && Math.abs(furthest - metrics.boundaryNudge) < 0.01
        },
        {
            act: () => {
                Motion.reduced = true;
                element.focused = true;
                Motion.pressed();
                nudge.play(Controller.Right);
            },
            holds: () => least === 1 && most === 1 && furthest === 0
        }
    ]

    function settledAt(level: real): bool {
        return Math.abs(lift.level - level) < 0.0001;
    }

    function next() {
        if (step === steps.length)
            return Qt.exit(failures);
        least = most = lift.level;
        furthest = 0;
        steps[step].act();
        settle.start();
    }

    Component.onCompleted: next()

    Metrics {
        id: metrics

        viewHeight: 1080
        uiScale: 1
    }

    Item {
        id: element

        property bool focused: false
        property bool launched: false

        width: 100
        height: 100
        transform: [
            Lift {
                id: lift

                target: element
                focused: element.focused
                launched: element.launched
                focusScale: Tokens.tileFocusScale
                onLevelChanged: {
                    root.least = Math.min(root.least, level);
                    root.most = Math.max(root.most, level);
                }
            },
            Nudge {
                id: nudge

                metrics: metrics
                onXChanged: root.furthest = Math.max(root.furthest, x)
            }
        ]
    }

    // Longer than any of the movements.
    Timer {
        id: settle

        interval: 1000
        onTriggered: {
            if (!root.steps[root.step].holds()) {
                console.error("failed: step", root.step, "level", lift.level, "from", root.least, "to", root.most, "nudge", root.furthest);
                root.failures += 1;
            }
            root.step += 1;
            root.next();
        }
    }
}
