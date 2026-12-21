pragma Singleton
import QtQuick

// Resolution-independent design tokens: colour, type families and weights,
// motion. Input timing (repeat, long press) is state and lives in Rust. Sizes depend on the window and live in Metrics.
// Specification: docs/design/design-system.md.
QtObject {
    // Surfaces
    readonly property color bgBase: "#101113"
    readonly property color bgRaised: "#18191c"
    readonly property color bgElevated: "#222428"
    readonly property color bgOverlay: bgRaised
    readonly property color scrim: Qt.rgba(0, 0, 0, 0.6)
    readonly property color dialogShadow: Qt.rgba(0, 0, 0, 0.4)
    readonly property color stroke: Qt.rgba(1, 1, 1, 0.08)
    readonly property color strokeStrong: Qt.rgba(1, 1, 1, 0.16)

    // Text
    readonly property color textPrimary: "#f2f3f5"
    readonly property color textSecondary: "#b3b6bc"
    readonly property color textTertiary: "#9a9ea5"
    readonly property color textDisabled: "#5a5d63"

    // Emphasis and focus. The interface has no hue of its own: accent is white.
    readonly property color accent: textPrimary
    readonly property color textOnAccent: bgBase
    readonly property color focusRing: "#ffffff"
    // A focused row or button inverts: light fill, dark content.
    readonly property color focusFill: textPrimary
    readonly property color textOnFocus: bgBase

    // Status
    readonly property color danger: "#ff6b6b"
    readonly property color dangerOnFocus: "#b3261e"
    readonly property color success: "#5fd38d"
    readonly property color warning: "#f2c14e"

    // Key colour of a game without art; its hue comes from the game id.
    readonly property real keySaturation: 0.32
    readonly property real keyLightness: 0.34

    // Type. Fallback to Greek, Cyrillic, CJK and Arabic faces is left to fontconfig.
    readonly property string fontFamily: "Atkinson Hyperlegible Next"
    readonly property int weightRegular: Font.Normal
    readonly property int weightBold: Font.Bold
    readonly property string iconFamily: "Material Symbols Rounded"

    // Motion, in milliseconds
    readonly property int durationFast: 100
    readonly property int durationBase: 160
    readonly property int durationSlow: 240
    readonly property int spinnerPeriod: 1000
    readonly property int spinnerMinimum: 500
    readonly property real idleDimLevel: 0.3
    readonly property int easingEnter: Easing.OutCubic
    readonly property int easingExit: Easing.InCubic
    readonly property int easingMove: Easing.InOutCubic
    // Scrolling follows a spring so a retargeted scroll keeps its velocity.
    readonly property real scrollSpring: 4.0
    readonly property real scrollDamping: 0.45
}
