import QtQuick
import Hearth.Design

// The only brand element: the name, in the interface typeface.
Text {
    required property Metrics metrics

    color: Tokens.textPrimary
    font.family: Tokens.fontFamily
    font.weight: Tokens.fontWeight
    font.pixelSize: metrics.wordmarkSize
    text: "Hearth"
}
