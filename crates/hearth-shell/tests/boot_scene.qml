import QtQuick
import Hearth.Design

Item {
    id: root

    property int failures: 0
    property int step: 0
    // Where the clock of the scene was at the last look.
    property real before: 0

    // What is done, how long it is left, then what holds.
    readonly property var steps: [
        {
            act: () => scene.visible = true,
            wait: 2500,
            holds: () => scene.moment.name === 1 && scene.moment.opacity === 1 && moves()
        },
        {
            // The name that shows leaves; it does not jump.
            act: () => {
                scene.leaving = true;
                check(scene.elapsed === 0 && scene.moment.name === 1 && scene.moment.letters > 8, "the name jumps");
            },
            wait: 1000,
            holds: () => dark() && !moves()
        },
        {
            act: () => {
                scene.visible = false;
                scene.leaving = false;
            },
            wait: 200,
            holds: () => scene.elapsed === 0 && !moves()
        },
        {
            // Over a screen, the H shows alone from the first picture.
            act: () => {
                scene.leaving = true;
                scene.visible = true;
                check(scene.moment.name === 0 && scene.moment.letters === 0 && scene.moment.opacity === 1, "the H is not alone");
            },
            wait: 1000,
            holds: () => dark() && !moves()
        },
        {
            act: () => {
                Motion.reduced = true;
                scene.leaving = false;
                check(scene.moment === scene.atRest, "the logo moves");
            },
            wait: 200,
            holds: () => scene.moment === scene.atRest && !moves()
        }
    ]

    function dark(): bool {
        return scene.moment.opacity === 0 && scene.moment.light === 0;
    }

    function moves(): bool {
        return scene.elapsed !== before;
    }

    function check(holds: bool, what: string) {
        if (!holds) {
            console.error("failed:", what);
            failures += 1;
        }
    }

    function next() {
        if (step === steps.length)
            return Qt.exit(failures);
        steps[step].act();
        settle.interval = steps[step].wait;
        settle.start();
    }

    Component.onCompleted: next()

    Metrics {
        id: metrics

        viewHeight: 1080
        uiScale: 1
    }

    BootScene {
        id: scene

        visible: false
        metrics: metrics
    }

    Timer {
        id: settle

        onTriggered: {
            root.before = scene.elapsed;
            look.start();
        }
    }

    // Longer than the time between two pictures.
    Timer {
        id: look

        interval: 100
        onTriggered: {
            root.check(root.steps[root.step].holds(), "step " + root.step + ", at " + scene.elapsed);
            root.step += 1;
            root.next();
        }
    }
}
