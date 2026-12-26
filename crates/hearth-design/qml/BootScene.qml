import QtQuick
import Hearth.Design

// Hearth's logo alone, on every output. Its flame lights and shows the name as
// the console starts, burns while it waits, and goes out as it powers off or
// restarts. Nothing waits for it.
Rectangle {
    id: root

    required property Metrics metrics
    // Whether the console powers off or restarts.
    property bool leaving: false
    // Whether the logo stays still, as with reduced motion.
    property bool still: Motion.reduced

    // Since the flame lit, or began to go out, in seconds.
    property real elapsed: clock.elapsedTime
    readonly property var moment: still ? atRest : leaving ? goesOut(elapsed) : lights(elapsed)
    // What showed of the name when the console began to stop.
    property var leftover: ({
            name: 0,
            letters: 0
        })
    // How it stands without a movement.
    readonly property var atRest: ({
            name: 1,
            arch: -1,
            letters: -1,
            light: 1,
            flame: 1,
            opacity: 1,
            low: 0,
            life: 0
        })

    // The part of the way from `from` to `to` where `time` is, from 0 to 1.
    function part(time: real, from: real, to: real): real {
        return Math.min(1, Math.max(0, (time - from) / (to - from)));
    }

    function smooth(x: real): real {
        return x * x * x * (x * (6 * x - 15) + 10);
    }

    function mix(from: real, to: real, x: real): real {
        return from + (to - from) * x;
    }

    // `arch` and `letters`: how far the light reaches, in heights of the H.
    // `name`: from the H alone in the middle to the whole name.
    function lights(time: real): var {
        const caught = Math.max(0, time - 0.15);
        // It catches, rises past its height and settles.
        const flame = 1 - Math.exp(-7.5 * caught) * (Math.cos(11 * caught) + 0.68 * Math.sin(11 * caught));
        return {
            name: smooth(part(time, 0.85, 1.6)),
            arch: mix(0.15, 1.7, 1 - Math.pow(1 - part(time, 0.2, 1.15), 4)),
            letters: 9 * smooth(part(time, 0.8, 2.2)),
            light: part(time, 0.18, 0.45),
            flame: flame,
            opacity: part(time, 0.15, 0.2),
            low: 0,
            life: mix(part(time, 0.3, 0.7), 0.4, part(time, 1.7, 2.6))
        };
    }

    // The H alone, once the name that showed has left. The screen goes dark
    // about 0.8 s after the console begins to stop, sooner on some machines:
    // the flame is out before, and a cut shows only a lower flame.
    function goesOut(time: real): var {
        const falls = smooth(part(time, 0.1, 0.45));
        // One last leap before it is out.
        const leap = 0.3 * Math.exp(-Math.pow((time - 0.5) / 0.05, 2));
        const out = part(time, 0.54, 0.64);
        const kept = 1 - smooth(part(time, 0, 0.35));
        return {
            name: kept * leftover.name,
            arch: mix(1.7, 0.43, falls),
            letters: kept * leftover.letters,
            light: mix(1, 0.55, falls) * (1 - part(time, 0.5, 0.65)),
            flame: (1 + leap) * (1 - 0.6 * out),
            opacity: 1 - out,
            low: falls,
            life: mix(0.4, 0.7, falls)
        };
    }

    color: Tokens.bgBase
    onLeavingChanged: {
        leftover = leaving ? lights(elapsed) : lights(0);
        clock.reset();
    }
    // The next time that the scene shows, it starts anew.
    onVisibleChanged: if (!visible)
        clock.reset()

    Wordmark {
        id: logo

        // The H alone is larger, and in the middle of the scene.
        readonly property real zoom: root.mix(1.6, 1, root.moment.name)

        x: root.width / 2 - zoom * root.mix(hearthX * factor, width / 2, root.moment.name)
        y: (root.height - zoom * height) / 2
        transformOrigin: Item.TopLeft
        scale: zoom
        metrics: root.metrics
        size: root.metrics.bootLogoSize
        archReach: root.moment.arch
        lettersReach: root.moment.letters
        light: root.moment.light
        flameScale: root.moment.flame
        flameOpacity: root.moment.opacity
        low: root.moment.low
        life: root.moment.life
        time: root.elapsed
    }

    FrameAnimation {
        id: clock

        running: root.visible && !root.still && (!root.leaving || elapsedTime < 0.7)
    }
}
