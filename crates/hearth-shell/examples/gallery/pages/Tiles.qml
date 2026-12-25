import QtQuick
import "../pieces"

// What a tile tells: its focus, and the marks on its cover.
Screen {
    id: root

    title: "Tiles"

    TileRow {
        y: root.metrics.contentTop
        metrics: root.metrics
        heading: "Focused, paused, its device off, downloading, without a cover"
        tile: root.metrics.libraryTile
        focusIndex: 0
        entries: [Prints.all[0], Object.assign({
                paused: true
            }, Prints.all[1]), Object.assign({
                mark: "power"
            }, Prints.all[2]), Object.assign({
                progress: 0.4
            }, Prints.all[3]), {
                name: "Amber Coast",
                cover: ""
            }]
    }
}
