import QtQuick
import Hearth.Design

// Text in one of the type styles of the design system.
Text {
    id: root

    enum Style {
        Display,
        Title,
        Heading,
        Body,
        Label,
        Caption
    }

    required property Metrics metrics
    property int textStyle: UiText.Body

    // Titles and names come from drives, displays and devices nearby.
    textFormat: Text.PlainText
    color: Tokens.textPrimary
    font.family: Tokens.fontFamily
    font.weight: Tokens.fontWeight
    font.pixelSize: [metrics.displaySize, metrics.titleSize, metrics.headingSize, metrics.bodySize, metrics.labelSize, metrics.captionSize][textStyle]
    lineHeightMode: Text.FixedHeight
    lineHeight: [metrics.displayLine, metrics.titleLine, metrics.headingLine, metrics.bodyLine, metrics.labelLine, metrics.captionLine][textStyle]
    verticalAlignment: Text.AlignVCenter
}
