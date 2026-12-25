pragma Singleton
import QtQuick

// Resolution-independent design tokens: colour, type family and weight,
// motion. Sizes depend on the window and live in Metrics; input timing is
// state and lives in the Rust shell.
// Specification: docs/design/design-system.md.
QtObject {
    // Colour
    readonly property color screenBlack: "#000000"
    readonly property color bgBase: "#101113"
    readonly property color bgRaised: "#18191c"
    readonly property color bgElevated: "#222428"
    readonly property color bgOverlay: bgRaised
    readonly property color scrim: Qt.rgba(0, 0, 0, 0.6)
    readonly property color scrimLight: Qt.rgba(0, 0, 0, 0.3)
    readonly property color stroke: Qt.rgba(1, 1, 1, 0.08)
    readonly property color strokeStrong: Qt.rgba(1, 1, 1, 0.16)
    // `stroke` over `bgBase`, for a tile that a picture must not show through
    readonly property color bgTile: Qt.tint(bgBase, stroke)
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

    // Type
    readonly property string fontFamily: "Manrope"
    readonly property int fontWeight: Font.Medium

    // Motion, in milliseconds
    readonly property int durationFast: 100
    readonly property int durationLeave: 90
    readonly property int durationBase: 160
    readonly property int durationSlow: 240
    readonly property int jumpLetterDuration: 600
    readonly property int easingEnter: Easing.OutCubic
    readonly property int easingExit: Easing.InCubic
    readonly property int easingMove: Easing.InOutCubic
    readonly property real idleDimLevel: 0.3
    readonly property int spinnerPeriod: 1000

    // Springs, in the units of SpringAnimation
    readonly property real scrollSpring: 6.7
    readonly property real scrollDamping: 0.54
    readonly property real liftSpring: 9.9
    readonly property real liftDamping: 0.49
    readonly property real liftEpsilon: 0.0005
    readonly property real panelSpring: 9.9
    readonly property real panelDamping: 0.62
    readonly property real nudgeSpring: 14.4
    readonly property real nudgeDamping: 0.48

    // The least part of a cover that shows when it fills a square tile
    readonly property real coverFillShare: 0.9

    // Size of an element that answers the player, over its size at rest
    readonly property real tileFocusScale: 1.04
    readonly property real buttonFocusScale: 1.08
    readonly property real pressScale: 0.96
    readonly property real rowPressScale: 0.985
    readonly property real launchScale: 1.5
    readonly property real dialogScale: 0.94
    readonly property real knobScale: 1.22
    readonly property int pressTime: 75

    // The most lines that the picture of a theme is read at, those of its file
    readonly property int themeHeight: 1440
}
