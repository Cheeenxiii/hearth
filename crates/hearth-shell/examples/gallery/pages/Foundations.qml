pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Gallery

// The type scale, the colours of surfaces and states, and the logo.
Screen {
    id: root

    title: "Foundations"

    Row {
        x: root.metrics.marginX
        y: root.metrics.contentTop
        spacing: root.metrics.space7

        Group {
            metrics: root.metrics
            name: "Type"

            Repeater {
                model: ["Display", "Title", "Heading", "Body", "Label", "Caption"]

                delegate: UiText {
                    required property string modelData
                    required property int index

                    metrics: root.metrics
                    textStyle: index
                    text: modelData
                }
            }
        }

        Column {
            spacing: root.metrics.space7

            Group {
                metrics: root.metrics
                name: "Surfaces and status"

                Row {
                    spacing: root.metrics.space2

                    Repeater {
                        model: [Tokens.bgBase, Tokens.bgRaised, Tokens.bgElevated, Tokens.strokeStrong, Tokens.accent, Tokens.success, Tokens.warning, Tokens.danger]

                        delegate: Rectangle {
                            required property color modelData

                            width: root.metrics.iconRow
                            height: width
                            radius: root.metrics.radiusSmall
                            color: modelData
                            border.color: Tokens.stroke
                        }
                    }
                }
            }

            Group {
                metrics: root.metrics
                name: "Logo"

                Wordmark {
                    metrics: root.metrics
                }
            }
        }
    }
}
