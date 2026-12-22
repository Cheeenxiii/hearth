pragma Singleton
import QtQuick

// Resolution-independent design tokens: colour, type family and weight,
// motion. Sizes depend on the window and live in Metrics; input timing is
// state and lives in the Rust shell.
// Specification: docs/design/design-system.md.
QtObject {
    // Colour
    readonly property color bgBase: "#101113"
    readonly property color bgRaised: "#18191c"
    readonly property color bgElevated: "#222428"
    readonly property color bgOverlay: bgRaised
    readonly property color scrim: Qt.rgba(0, 0, 0, 0.6)
    readonly property color scrimLight: Qt.rgba(0, 0, 0, 0.3)
    readonly property color stroke: Qt.rgba(1, 1, 1, 0.08)
    readonly property color strokeStrong: Qt.rgba(1, 1, 1, 0.16)
    readonly property color textPrimary: "#f2f3f5"
    readonly property color textSecondary: "#c3c6cc"
    readonly property color textTertiary: "#9a9ea5"
    readonly property color textDisabled: "#5a5d63"
    readonly property color accent: textPrimary
    readonly property color textOnAccent: bgBase
    readonly property color focusRing: "#ffffff"
    readonly property color focusFill: textPrimary
    readonly property color textOnFocus: bgBase
    readonly property color danger: "#ff6b6b"
    readonly property color success: "#5fd38d"
    readonly property color warning: "#f2c14e"

    // Parts of the storage
    readonly property color usageGames: "#3987e5"
    readonly property color usageSaves: "#d55181"
    readonly property color usageOther: textSecondary
    readonly property color usageFree: strokeStrong

    // Key colour of a game: its hue comes from the game id.
    readonly property real keySaturation: 0.32
    readonly property real keyLightness: 0.34

    // Type
    readonly property string fontFamily: "Manrope"
    readonly property int fontWeight: Font.Medium

    // Motion, in milliseconds
    readonly property int durationFast: 100
    readonly property int durationBase: 160
    readonly property int durationSlow: 240
    readonly property int easingEnter: Easing.OutCubic
    readonly property int easingExit: Easing.InCubic
    readonly property int easingMove: Easing.InOutCubic
    readonly property real idleDimLevel: 0.3
    readonly property int spinnerPeriod: 1000
    readonly property real scrollSpring: 4.0
    readonly property real scrollDamping: 0.45
}
