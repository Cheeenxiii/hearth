import QtQml

// Sizes for one window, in that window's logical pixels. Values are designed
// on a 1080-line screen and scale with the window's height; the "Interface
// size" setting multiplies the result.
// Specification: docs/design/design-system.md.
QtObject {
    required property real viewWidth
    required property real viewHeight
    // The height of a built-in panel in millimetres (`Panels.height`), or 0.
    required property real panelHeight
    required property real uiScale

    // The millimetres of a unit on a 7-inch 1280x800 panel, 94.2 high: on a
    // smaller one the text would be too small to read.
    readonly property real handheldUnit: 94.2 / 1080
    // The units that every screen has at least: the layouts need them.
    readonly property int leastWidth: 800
    readonly property int leastHeight: 600
    readonly property real readableUnit: panelHeight > 0 ? handheldUnit * viewHeight / panelHeight : 0
    readonly property real unit: Math.min(Math.max(viewHeight / 1080, readableUnit) * uiScale, viewHeight / leastHeight, viewWidth / leastWidth)
    // Whether the screen has the layouts of a small one: two columns do not fit
    // side by side, or the others are too high.
    readonly property bool narrow: viewWidth < 1100 * unit || viewHeight < 700 * unit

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
    readonly property real marginX: (narrow ? 32 : 64) * unit
    readonly property real marginTop: (narrow ? 24 : 40) * unit
    readonly property real marginBottom: (narrow ? 24 : 36) * unit
    readonly property real radiusSmall: 8 * unit
    readonly property real radiusMedium: 16 * unit
    readonly property real radiusLarge: 22 * unit
    readonly property real radiusDialog: 28 * unit
    readonly property real focusGap: 4 * unit
    readonly property real focusRingWidth: 5 * unit
    readonly property real focusFrameWidth: 4 * unit
    // The cover of the title that home shows: in its row, or over it on a narrow
    // screen, beside its name.
    readonly property real homeTile: narrow ? Math.min(0.46 * viewWidth, viewHeight - 322 * unit) : 360 * unit
    // The cover of a game that takes the screen, in its centre.
    readonly property real launchCover: 0.6 * viewHeight
    readonly property real homeTop: marginTop + statusBarHeight + space3
    readonly property real recentTile: narrow ? 92 * unit : homeTile
    readonly property real homeTileGap: (narrow ? 20 : 28) * unit
    // The page of a title: its cover, and beside it the words and the actions, or
    // only the words where the actions would leave it too little room.
    // 800 is what four actions take, and 440 the height of a name of two lines, its
    // facts and the actions.
    readonly property real itemRoom: viewWidth - 2 * marginX - space7 - 800 * unit
    readonly property bool itemBeside: !narrow && itemRoom >= 440 * unit
    readonly property real itemTop: narrow ? marginTop + space3 : contentTop
    readonly property real itemCover: itemBeside ? Math.min(0.42 * viewWidth, contentBottom - contentTop - space5, itemRoom) : Math.min(0.4 * viewWidth, contentBottom - itemTop - space5 - systemButton - 2 * space3 - labelLine)
    readonly property real homeRowGap: 74 * unit
    readonly property real systemRowBottom: 146 * unit
    // The least width of a tile of the library, or the greatest on a narrow
    // screen, where whole rows make a page.
    readonly property real libraryTile: (narrow ? 182 : 228) * unit
    readonly property real libraryGap: (narrow ? 20 : 32) * unit
    // The line of the focused title, over the hints.
    readonly property real libraryNameTop: viewHeight - 126 * unit
    readonly property real systemButton: (narrow ? 72 : 96) * unit
    readonly property real systemButtonGap: 40 * unit
    readonly property real homeButton: narrow ? 52 * unit : systemButton
    readonly property real homeButtonIcon: narrow ? 36 * unit : systemButtonIcon
    readonly property real homeButtonGap: narrow ? space3 : systemButtonGap
    readonly property real systemButtonIcon: (narrow ? 40 : 52) * unit
    readonly property real profileButton: 52 * unit
    readonly property int profileTile: Math.round(192 * unit)
    readonly property int profileTileGap: Math.round(16 * unit)
    readonly property real avatarTile: 144 * unit
    readonly property real avatarGap: 32 * unit
    // Of the disc's width.
    readonly property real avatarIcon: 0.75
    readonly property real profileAvatar: (narrow ? 180 : 360) * unit
    readonly property real rowHeight: (narrow ? 68 : 80) * unit
    // Over and under the text of a frame.
    readonly property real frameRoom: (narrow ? 12 : 16) * unit
    readonly property real touchTarget: 80 * unit
    readonly property int touchSlop: Math.round(24 * unit)
    readonly property real rowPadding: (narrow ? 20 : 28) * unit
    readonly property real iconSize: 48 * unit
    readonly property real glyphSize: 48 * unit
    // Of the page that shows every button of a controller.
    readonly property real testGlyph: (narrow ? 32 : 48) * unit
    readonly property real testGlyphRoom: narrow ? space1 : space2
    readonly property real iconRow: 44 * unit
    readonly property real chevronSize: 36 * unit
    readonly property real iconGap: 20 * unit
    readonly property real chevronOffset: 12 * unit
    readonly property real panelValueMaxWidth: 230 * unit
    readonly property real emptyStateIcon: 96 * unit
    readonly property real buttonHeight: (narrow ? 68 : 80) * unit
    readonly property real buttonMinWidth: 280 * unit
    readonly property real buttonStackWidth: 440 * unit
    readonly property real buttonPadding: 40 * unit
    readonly property real overlayPanelWidth: 640 * unit
    readonly property real dialogWidth: Math.min(800 * unit, viewWidth - 2 * marginX)
    readonly property real choiceWidth: Math.min(640 * unit, viewWidth - 2 * marginX)
    readonly property real calloutWidth: 400 * unit
    readonly property real calloutHeight: 72 * unit
    readonly property real calloutGap: 96 * unit
    readonly property real calloutLine: 2 * unit
    readonly property real calloutLineLit: 4 * unit
    readonly property real calloutDot: 14 * unit
    readonly property real panelPaddingX: 32 * unit
    readonly property real panelPaddingY: (narrow ? 24 : 40) * unit
    readonly property real panelFade: 48 * unit
    // Of the width of the screen, for the rows of a list beside what they show.
    readonly property real listShare: 0.46
    // The first header of a list, under its tabs.
    readonly property real settingsTop: contentTop + space4
    readonly property real previewIcon: 150 * unit
    readonly property real previewHeight: Math.min(460 * unit, contentBottom - settingsTop - 260 * unit)
    readonly property real descriptionBottom: (narrow ? 84 : 100) * unit
    readonly property real contentTop: (narrow ? 92 : 132) * unit
    readonly property real contentBottom: viewHeight - (narrow ? 84 : 100) * unit
    readonly property real tabBarTop: narrow ? marginTop : 122 * unit
    readonly property real tabbedContentTop: narrow ? marginTop + 72 * unit : 224 * unit
    readonly property real tabPaddingX: 26 * unit
    readonly property real tabPaddingY: 8 * unit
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
    readonly property real hintGlyphGap: 12 * unit
    readonly property real hintGap: (narrow ? 24 : 36) * unit
    readonly property real noticeHeight: 80 * unit
    readonly property real noticeMaxWidth: Math.min(960 * unit, viewWidth - 2 * marginX)
    readonly property real levelIndicatorWidth: 480 * unit
    readonly property real stepDot: 12 * unit
    readonly property real stepDotActive: 36 * unit
    readonly property real scrollIndicatorWidth: 4 * unit
    readonly property real scrollIndicatorRadius: 2 * unit
    readonly property real scrollIndicatorGap: narrow ? space1 : space4
    readonly property real playerDot: 40 * unit
    readonly property real readingWidth: 1040 * unit
    readonly property real bootMessageWidth: 960 * unit
    readonly property real dialogPadding: (narrow ? 24 : 48) * unit
    readonly property real dialogArt: (narrow ? 96 : 120) * unit
    readonly property real panelArt: (narrow ? 80 : 96) * unit
    readonly property real rowArt: 56 * unit
    readonly property real jumpLetter: 160 * unit
    readonly property real keyboardMaxWidth: 1600 * unit
    readonly property real keyboardMaxHeight: 520 * unit
    // Of a key that names what it does, beside the glyph of its button.
    readonly property real keyIcon: (narrow ? 32 : 44) * unit
    readonly property real keyGap: 8 * unit
    readonly property real textFieldHeight: (narrow ? 72 : 96) * unit
    readonly property real textFieldWidth: 960 * unit
    readonly property real textFieldZone: (narrow ? 140 : 220) * unit
    readonly property real boundaryNudge: 15 * unit
    readonly property real panelSlide: 110 * unit
    readonly property real noticeDrop: 66 * unit
    readonly property real travelEpsilon: 0.1 * unit
    readonly property real burnInShift: 24 * unit
    readonly property int wordmarkSize: Math.round(72 * unit)
    readonly property real companionArt: (narrow ? 325 : 420) * unit
    readonly property int companionClockSize: Math.round(120 * unit)

    // A grid in a window `width` pixels wide: as many columns of at least
    // `tile`, `gap` apart, as fit between the `marginX` margins, the tiles
    // widened to fill the row.
    function gridColumns(width: real, tile: real, gap: real): int {
        return Math.max(1, Math.floor((width - 2 * marginX + gap) / (tile + gap)));
    }

    function gridTileWidth(width: real, tile: real, gap: real): real {
        const columns = gridColumns(width, tile, gap);
        return (width - 2 * marginX - (columns - 1) * gap) / columns;
    }

    function libraryColumns(width: real): int {
        return narrow ? Math.ceil((width - 2 * marginX + libraryGap) / (libraryTile + libraryGap)) : gridColumns(width, libraryTile, libraryGap);
    }

    function libraryTileWidth(width: real): real {
        const columns = libraryColumns(width);
        return (width - 2 * marginX - (columns - 1) * libraryGap) / columns;
    }

    function avatarColumns(width: real): int {
        return gridColumns(width, avatarTile, avatarGap);
    }

    function avatarTileWidth(width: real): real {
        return gridTileWidth(width, avatarTile, avatarGap);
    }

    // The profiles that a row holds at least.
    readonly property int profilesAcross: narrow ? 4 : 8

    // The column of a profile, narrow enough for `profilesAcross` in `available`.
    function profileTileWidth(available: real): int {
        return Math.min(profileTile, Math.floor((available - (profilesAcross - 1) * profileTileGap) / profilesAcross));
    }

    // The profiles that `available` holds side by side.
    function profileColumns(available: real): int {
        return Math.max(profilesAcross, Math.floor((available + profileTileGap) / (profileTileWidth(available) + profileTileGap)));
    }
}
