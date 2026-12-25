import QtQuick
import Hearth.Design
import Hearth.Shell
import "../pieces"

// The empty state of any page, on T4 Stage.
Screen {
    id: root

    title: "All my games"
    hints: [
        {
            button: HintBar.Back,
            label: "Back"
        },
        {
            button: HintBar.Accept,
            label: "Pair a device"
        }
    ]

    StageTemplate {
        anchors.fill: parent
        metrics: root.metrics
        shell: root.shell
        icon: "devices"
        title: "No other device yet"
        body: "Pair your other consoles to find all your games here."
        action: "Pair a device"
        actionFocused: true
    }
}
