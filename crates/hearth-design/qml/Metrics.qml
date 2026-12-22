import QtQml

// Sizes for one window, in that window's logical pixels. Values are designed
// on a 1080-line screen and scale with the window's height; the "Interface
// size" setting multiplies the result.
// Specification: docs/design/design-system.md.
QtObject {
    required property real viewHeight
    required property real uiScale

    readonly property real unit: viewHeight / 1080 * uiScale

    // Type styles: pixel size and line height, rounded to whole pixels
    readonly property int displaySize: Math.round(64 * unit)
    readonly property int displayLine: Math.round(72 * unit)
    readonly property int titleSize: Math.round(44 * unit)
    readonly property int titleLine: Math.round(52 * unit)
    readonly property int headingSize: Math.round(38 * unit)
    readonly property int headingLine: Math.round(46 * unit)
    readonly property int bodySize: Math.round(32 * unit)
    readonly property int bodyLine: Math.round(42 * unit)
    readonly property int labelSize: Math.round(30 * unit)
    readonly property int labelLine: Math.round(38 * unit)
    readonly property int captionSize: Math.round(26 * unit)
    readonly property int captionLine: Math.round(32 * unit)

    // Sizes
    readonly property real space1: 4 * unit
    readonly property real space2: 8 * unit
    readonly property real space3: 16 * unit
    readonly property real space4: 24 * unit
    readonly property real space5: 32 * unit
    readonly property real space6: 48 * unit
    readonly property real space7: 64 * unit
    readonly property real marginX: 64 * unit
    readonly property real marginTop: 40 * unit
    readonly property real marginBottom: 36 * unit
    readonly property real radiusSmall: 8 * unit
    readonly property real radiusMedium: 16 * unit
    readonly property real radiusLarge: 22 * unit
    readonly property real radiusDialog: 28 * unit
    readonly property real focusGap: 4 * unit
    readonly property real focusRingWidth: 5 * unit
    readonly property real focusFrameWidth: 4 * unit
    readonly property real homeTile: 360 * unit
    readonly property real homeTileGap: 28 * unit
    readonly property real homeRowGap: 74 * unit
    readonly property real systemRowBottom: 146 * unit
    readonly property real libraryTile: 228 * unit
    readonly property real libraryGapX: 32 * unit
    readonly property real libraryGapY: 92 * unit
    readonly property real systemButton: 96 * unit
    readonly property real systemButtonGap: 40 * unit
    readonly property real systemButtonIcon: 52 * unit
    readonly property real rowHeight: 80 * unit
    readonly property real rowPadding: 28 * unit
    readonly property real iconSize: 48 * unit
    readonly property real glyphSize: 48 * unit
    readonly property real iconRow: 44 * unit
    readonly property real chevronSize: 36 * unit
    readonly property real iconGap: 20 * unit
    readonly property real chevronOffset: 12 * unit
    readonly property real panelValueMaxWidth: 230 * unit
    readonly property real emptyStateIcon: 96 * unit
    readonly property real buttonHeight: 80 * unit
    readonly property real buttonMinWidth: 280 * unit
    readonly property real buttonStackWidth: 440 * unit
    readonly property real buttonPadding: 40 * unit
    readonly property real overlayPanelWidth: 640 * unit
    readonly property real dialogWidth: 800 * unit
    readonly property real choiceWidth: 640 * unit
    readonly property real calloutWidth: 400 * unit
    readonly property real calloutHeight: 72 * unit
    readonly property real calloutGap: 96 * unit
    readonly property real calloutLine: 2 * unit
    readonly property real calloutLineLit: 4 * unit
    readonly property real calloutDot: 14 * unit
    readonly property real panelPaddingX: 32 * unit
    readonly property real panelPaddingY: 40 * unit
    readonly property real panelFade: 48 * unit
    readonly property real settingsNavWidth: 470 * unit
    readonly property real descriptionBottom: 100 * unit
    readonly property real contentTop: 132 * unit
    readonly property real contentBottom: viewHeight - 100 * unit
    readonly property real hintFade: 40 * unit
    readonly property real stageTextWidth: 720 * unit
    readonly property real stageControlWidth: 720 * unit
    readonly property real stageControlOffset: 32 * unit
    readonly property real statusBarHeight: 52 * unit
    readonly property int clockSize: Math.round(40 * unit)
    readonly property real toggleWidth: 64 * unit
    readonly property real toggleHeight: 36 * unit
    readonly property real sliderTrack: 8 * unit
    readonly property real sliderKnob: 28 * unit
    readonly property real sliderValueWidth: 112 * unit
    readonly property real controlTrack: 240 * unit
    readonly property real meterHeight: 12 * unit
    readonly property real tabPaddingX: 26 * unit
    readonly property real tabPaddingY: 8 * unit
    readonly property real hintGlyphGap: 12 * unit
    readonly property real hintGap: 36 * unit
    readonly property real noticeHeight: 80 * unit
    readonly property real noticeMaxWidth: 960 * unit
    readonly property real levelIndicatorWidth: 480 * unit
    readonly property real stepDot: 12 * unit
    readonly property real stepDotActive: 36 * unit
    readonly property real scrollIndicatorWidth: 4 * unit
    readonly property real scrollIndicatorRadius: 2 * unit
    readonly property real playerDot: 40 * unit
    readonly property real readingWidth: 1040 * unit
    readonly property real bootMessageWidth: 960 * unit
    readonly property real dialogArt: 120 * unit
    readonly property real panelArt: 96 * unit
    readonly property real rowArt: 56 * unit
    readonly property real jumpLetter: 160 * unit
    readonly property real keyboardMaxWidth: 1600 * unit
    readonly property real keyboardMaxHeight: 520 * unit
    readonly property real keyGap: 8 * unit
    readonly property real textFieldHeight: 96 * unit
    readonly property real textFieldWidth: 960 * unit
    readonly property real textFieldZone: 220 * unit
    readonly property real boundaryNudge: 8 * unit
    readonly property real panelSlide: 24 * unit
    readonly property real burnInShift: 24 * unit
    readonly property int wordmarkSize: Math.round(72 * unit)
    readonly property real companionArt: 420 * unit
    readonly property int companionClockSize: Math.round(120 * unit)

    // Library grid in a window `width` pixels wide: as many columns of at
    // least `libraryTile`, `libraryGapX` apart, as fit between the `marginX`
    // margins, the tiles widened to fill the row.
    function libraryColumns(width: real): int {
        return Math.max(1, Math.floor((width - 2 * marginX + libraryGapX) / (libraryTile + libraryGapX)));
    }

    function libraryTileWidth(width: real): real {
        const columns = libraryColumns(width);
        return (width - 2 * marginX - (columns - 1) * libraryGapX) / columns;
    }
}
