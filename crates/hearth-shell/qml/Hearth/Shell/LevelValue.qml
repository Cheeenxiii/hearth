import QtQuick
import Hearth.Design

// The value of a level beside its track, as wide for every value, so that the
// track keeps its length.
UiText {
    id: root

    // In percent; negative while there is nothing to adjust.
    required property int level
    required property bool muted

    width: Math.max(metrics.sliderValueWidth, Math.ceil(widest.advanceWidth))
    font.features: {
        "tnum": 1
    }
    horizontalAlignment: Text.AlignRight
    text: Strings.level(level, muted)

    TextMetrics {
        id: widest

        font: root.font
        text: Strings.muted
    }
}
