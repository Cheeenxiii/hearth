import QtQuick
import Hearth.Design
import Hearth.Shell

// The H of the logo alone, over any picture. Its flame falls to its embers as
// the console goes to sleep, and rises as it wakes; the picture then shows
// again.
Rectangle {
    id: root

    required property Metrics metrics
    required property int phase
    // From 0, as it burns, to 1, its embers.
    property real low: 0

    // How much larger than in the name, as in the boot scene.
    readonly property real zoom: 1.6

    color: Tokens.bgBase
    opacity: 0
    visible: opacity > 0

    states: [
        State {
            name: "calms"
            when: root.phase === Shell.FlameCalms

            PropertyChanges {
                root.opacity: 1
                root.low: 1
            }
        },
        // Without a transition: the console may be suspended at once, and shows
        // nothing else as it wakes.
        State {
            name: "embers"
            when: root.phase === Shell.FlameEmbers

            PropertyChanges {
                root.opacity: 1
                root.low: 1
            }
        },
        State {
            name: "rises"
            when: root.phase === Shell.FlameRises

            PropertyChanges {
                root.opacity: 1
                root.low: 0
            }
        }
    ]

    // They end within the time that the shell leaves to the flame.
    transitions: [
        Transition {
            to: "calms"

            Fade {}
            Burn {}
        },
        Transition {
            to: "rises"

            Fade {}
            Burn {}
        },
        Transition {
            to: ""

            Fade {}
        }
    ]

    component Fade: NumberAnimation {
        property: "opacity"
        duration: Tokens.durationSlow
        easing.type: Tokens.easingMove
    }

    component Burn: SequentialAnimation {
        PauseAnimation {
            duration: Tokens.durationFast
        }
        NumberAnimation {
            property: "low"
            duration: Tokens.durationSlow
            easing.type: Tokens.easingMove
        }
    }

    Wordmark {
        id: logo

        x: root.width / 2 - root.zoom * hearthX * factor
        y: (root.height - root.zoom * height) / 2
        transformOrigin: Item.TopLeft
        scale: root.zoom
        metrics: root.metrics
        size: root.metrics.bootLogoSize
        archReach: 1.7 - 1.27 * root.low
        lettersReach: 0
        light: 1 - 0.45 * root.low
        low: root.low
        life: 0.4 + 0.3 * root.low
        time: clock.elapsedTime
    }

    FrameAnimation {
        id: clock

        running: root.visible && root.phase !== Shell.FlameEmbers
    }
}
