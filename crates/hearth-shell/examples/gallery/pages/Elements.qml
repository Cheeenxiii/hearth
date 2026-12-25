pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell
import "../pieces"

// The rows, the buttons and what tells progress: at rest, focused and greyed.
Screen {
    id: root

    title: "Elements"
    hints: [
        {
            button: HintBar.Action,
            label: "Sort and filter"
        },
        {
            button: HintBar.Back,
            label: "Back"
        },
        {
            button: HintBar.Accept,
            label: "Choose"
        }
    ]

    Row {
        x: root.metrics.marginX
        y: root.metrics.contentTop
        spacing: root.metrics.space7

        Group {
            metrics: root.metrics
            name: "Rows"
            width: root.metrics.overlayPanelWidth

            MenuRow {
                width: parent.width
                metrics: root.metrics
                icon: "monitor"
                text: "Display"
                focused: true
                opensPage: true
            }

            MenuRow {
                width: parent.width
                metrics: root.metrics
                text: "Interface size"
                value: "Standard"
            }

            MenuRow {
                width: parent.width
                metrics: root.metrics
                text: "Reduced motion"
                toggles: true
                on: true
            }

            MenuRow {
                width: parent.width
                metrics: root.metrics
                text: "Chosen"
                mark: "check"
            }

            MenuRow {
                width: parent.width
                metrics: root.metrics
                text: "Greyed"
                value: "No network"
                held: true
            }
        }

        Column {
            spacing: root.metrics.space5

            Group {
                metrics: root.metrics
                name: "Buttons"

                Row {
                    spacing: root.metrics.space3

                    PillButton {
                        metrics: root.metrics
                        text: "Focused"
                        focused: true
                    }

                    PillButton {
                        metrics: root.metrics
                        text: "Greyed"
                        held: true
                    }
                }

                ActionRow {
                    metrics: root.metrics
                    icon: "play"
                    action: "Play"
                    focusIndex: 1
                    others: [
                        {
                            icon: "download-simple",
                            text: "Download"
                        },
                        {
                            icon: "dots-three",
                            text: "More"
                        }
                    ]
                }
            }

            Group {
                metrics: root.metrics
                name: "Progress"

                ProgressBar {
                    width: root.metrics.buttonStackWidth
                    metrics: root.metrics
                    share: 0.6
                }

                Spinner {
                    metrics: root.metrics
                }
            }
        }
    }
}
