import QtQuick
import Hearth.Design
import Hearth.Shell

Item {
    id: root

    property int failures: 0
    property int step: 0

    // Each phase, what holds at once, then what holds once it has moved.
    readonly property var steps: [
        {
            phase: Shell.FlameCalms,
            atOnce: () => flame.opacity < 1 && flame.low === 0,
            then: () => flame.opacity === 1 && flame.low === 1
        },
        {
            phase: Shell.FlameEmbers,
            atOnce: () => flame.opacity === 1 && flame.low === 1,
            then: () => flame.opacity === 1 && flame.low === 1
        },
        {
            phase: Shell.FlameRises,
            atOnce: () => flame.opacity === 1 && flame.low === 1,
            then: () => flame.opacity === 1 && flame.low === 0
        },
        {
            phase: Shell.FlameOut,
            atOnce: () => flame.visible,
            then: () => !flame.visible
        },
        {
            // Asleep behind dark displays: nothing of the picture is left.
            phase: Shell.FlameEmbers,
            atOnce: () => flame.opacity === 1 && flame.low === 1,
            then: () => flame.opacity === 1 && flame.low === 1
        }
    ]

    function check(holds: bool, when: string) {
        if (!holds) {
            console.error("failed: step", step, when, "opacity", flame.opacity, "low", flame.low);
            failures += 1;
        }
    }

    function next() {
        if (step === steps.length)
            return Qt.exit(failures);
        flame.phase = steps[step].phase;
        check(steps[step].atOnce(), "at once");
        settle.start();
    }

    Component.onCompleted: next()

    Metrics {
        id: metrics

        viewHeight: 1080
        uiScale: 1
    }

    SleepFlame {
        id: flame

        phase: Shell.FlameOut
        metrics: metrics
    }

    Timer {
        id: settle

        interval: 1000
        onTriggered: {
            root.check(root.steps[root.step].then(), "settled");
            root.step += 1;
            root.next();
        }
    }
}
