import QtQuick

// The word "Hearth" in the interface typeface: the only brand element.
Text {
    required property Metrics metrics

    color: Tokens.textPrimary
    font.family: Tokens.fontFamily
    font.weight: Tokens.fontWeight
    font.pixelSize: metrics.wordmarkSize
    text: "Hearth"
}
