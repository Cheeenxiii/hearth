import Hearth.Design

// A Kenney Input Prompts glyph by name.
PathShape {
    required property string name

    path: Glyphs.path(name)
    drawingSize: Glyphs.drawingSize
    drawingOffset: Glyphs.margin
}
