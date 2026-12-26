import QtQuick
import Hearth.Design
import Hearth.Shell
import Gallery

// T11 Item.
Screen {
    id: root

    readonly property var game: Prints.all[1]

    hints: [
        {
            button: HintBar.Menu,
            label: "More"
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

    GameTile {
        id: cover

        x: root.metrics.marginX
        y: root.metrics.contentTop
        width: root.metrics.homeTile
        height: width
        metrics: root.metrics
        name: root.game.name
        cover: root.game.cover
    }

    Column {
        id: about

        anchors.left: cover.right
        anchors.leftMargin: root.metrics.space6
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        y: cover.y
        spacing: root.metrics.space5

        Title {
            width: parent.width
            metrics: root.metrics
            name: root.game.name
            facts: "Adventure · 2019 · 640 MB · On the home server"
            lines: 2
        }

        UiText {
            width: Math.min(parent.width, root.metrics.readingWidth)
            metrics: root.metrics
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
            maximumLineCount: 4
            elide: Text.ElideRight
            text: "A lamplighter follows the last river boat through a valley where the lights went out one by one."
        }

        ActionRow {
            metrics: root.metrics
            icon: "download-simple"
            action: "Download"
            others: [
                {
                    icon: "plus",
                    text: "My list"
                },
                {
                    icon: "dots-three",
                    text: "More"
                }
            ]
        }
    }

    TileRow {
        y: Math.max(cover.y + cover.height, about.y + about.height) + root.metrics.space6
        metrics: root.metrics
        heading: "More like this"
        tile: root.metrics.libraryTile
        entries: Prints.some(4, 9)
    }
}
