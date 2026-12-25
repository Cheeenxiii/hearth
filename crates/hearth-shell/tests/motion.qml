import QtQuick
import Hearth.Design
import Hearth.Shell

Item {
    id: root

    property int failures: 0
    property int step: 0
    // The least and the most that the lift reached in the step, and the
    // furthest that the nudge went, on both sides.
    property real least: 0
    property real most: 0
    property real furthest: 0
    property real back: 0
    // Whether the pages that leave and enter ever showed together.
    property bool mixed: false

    readonly property var pictures: Array.from(pages.children).filter(child => child instanceof ShaderEffectSource)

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
            act: () => element.focused = false,
            holds: () => settledAt(1)
        },
        {
            act: () => Motion.pressed(),
            holds: () => least === 1 && most === 1
        },
        {
            act: () => nudge.play(Controller.Right),
            holds: () => nudge.x === 0 && nudge.y === 0 && Math.abs(furthest - metrics.boundaryNudge) < 0.01 && back < -0.5
        },
        {
            act: () => launch.launched = 3,
            holds: () => launch.away === 3 && launch.level === 1 && launch.opening === 0 && Math.abs(launch.from.x) < 0.0001
        },
        {
            act: () => launch.inFront = true,
            holds: () => launch.opening === 1
        },
        {
            act: () => {
                launch.launched = -1;
                launch.inFront = false;
            },
            holds: () => launch.away === -1 && launch.level === 0 && launch.opening === 0
        },
        {
            act: () => {
                Motion.reduced = true;
                element.focused = true;
                Motion.pressed();
                nudge.play(Controller.Right);
            },
            holds: () => least === 1 && most === 1 && furthest === 0
        },
        {
            act: () => {
                launch.launched = 3;
                launch.inFront = true;
            },
            holds: () => launch.game === 3 && launch.away === -1 && launch.level === 1 && launch.opening === 0
        },
        {
            act: () => {
                launch.launched = -1;
                launch.inFront = false;
            },
            holds: () => launch.game === -1
        },
        {
            act: () => turn("second"),
            holds: () => turned()
        },
        {
            act: () => turn("third", "first"),
            holds: () => turned()
        }
    ]

    function settledAt(level: real): bool {
        return Math.abs(lift.level - level) < 0.0001;
    }

    // The page that leaves stays as it was, even when another change follows
    // at once.
    function turn(...names) {
        const left = pages.current;
        for (const name of names)
            pages.page = name;
        if (left.live || left.opacity !== 1 || pages.current.opacity !== 0) {
            console.error("failed: the page that leaves changes");
            failures += 1;
        }
    }

    function turned(): bool {
        return !mixed && pictures.every(picture => picture.live === (picture === pages.current) && picture.opacity === (picture.live ? 1 : 0));
    }

    function compare() {
        mixed = mixed || pictures.every(picture => picture.opacity > 0);
    }

    function next() {
        if (step === steps.length)
            return Qt.exit(failures);
        least = most = lift.level;
        furthest = back = 0;
        steps[step].act();
        settle.start();
    }

    Component.onCompleted: next()

    Metrics {
        id: metrics

        viewWidth: 1920
        viewHeight: 1080
        panelHeight: 0
        uiScale: 1
    }

    Item {
        id: element

        property bool focused: false

        width: 100
        height: 100
        transform: [
            Lift {
                id: lift

                target: element
                focused: element.focused
                focusScale: Tokens.tileFocusScale
                onLevelChanged: {
                    root.least = Math.min(root.least, level);
                    root.most = Math.max(root.most, level);
                }
            },
            Nudge {
                id: nudge

                metrics: metrics
                onXChanged: {
                    root.furthest = Math.max(root.furthest, x);
                    root.back = Math.min(root.back, x);
                }
            }
        ]
    }

    LaunchCover {
        id: launch

        width: 1920
        height: 1080
        metrics: metrics
        launched: -1
        inFront: false
        tileOf: () => element
    }

    Pages {
        id: pages

        page: "first"
    }

    Instantiator {
        model: root.pictures

        delegate: Connections {
            required property ShaderEffectSource modelData

            target: modelData

            function onOpacityChanged() {
                // Once both have moved.
                Qt.callLater(root.compare);
            }
        }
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
