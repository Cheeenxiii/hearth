import QtQuick
import Hearth.Design
import "../pieces"

// T10 Browse.
Screen {
    id: root

    readonly property list<var> started: Prints.some(0, 6)

    title: "All my games"
    aside: "412 games"
    tabs: ["Selection", "All", "Available"]
    hints: [
        {
            button: HintBar.Menu,
            label: "Options"
        },
        {
            button: HintBar.Back,
            label: "Back"
        },
        {
            button: HintBar.Accept,
            label: "Download"
        }
    ]

    Title {
        id: focused

        x: root.metrics.marginX
        y: root.metrics.tabbedContentTop
        width: parent.width - 2 * x
        metrics: root.metrics
        name: root.started[0].name
        facts: "Played on the living room console, 3 days ago · 4 h 10 min · 16 MB"
    }

    Column {
        anchors.top: focused.bottom
        anchors.topMargin: root.metrics.space5
        spacing: root.metrics.space6

        TileRow {
            metrics: root.metrics
            heading: "Continue"
            tile: root.metrics.homeTile
            focusIndex: 0
            entries: [root.started[0], root.started[1], Object.assign({
                    mark: "power"
                }, root.started[2]), Object.assign({
                    progress: 0.4
                }, root.started[3]), root.started[4], root.started[5]]
        }

        TileRow {
            metrics: root.metrics
            heading: "Never played"
            tile: root.metrics.libraryTile
            entries: Prints.some(6, 9)
        }
    }
}
