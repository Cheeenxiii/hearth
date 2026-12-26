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
            holds: () => nudge.x === 0 && nudge.y === 0 && Math.abs(furthest - metrics.boundaryNudge) < 0.01 && back < -0.5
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

    // A scroll that is not a number stays so, and its spring never settles.
    function checkUnsized() {
        if (unsized.libraryColumns(0) !== 1 || !isFinite(unsized.libraryTileWidth(0))) {
            console.error("failed: the grid of a window without a size yet");
            failures += 1;
        }
    }

    Component.onCompleted: {
        checkUnsized();
        next();
    }

    Metrics {
        id: unsized

        viewHeight: 0
        uiScale: 1
    }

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
                onXChanged: {
                    root.furthest = Math.max(root.furthest, x);
                    root.back = Math.min(root.back, x);
                }
            }
        ]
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
