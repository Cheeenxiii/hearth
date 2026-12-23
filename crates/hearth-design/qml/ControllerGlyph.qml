import Hearth.Design

// A button of the player's controller, drawn as printed on it.
ButtonGlyph {
    // A Controller.ControllerButton; no drawing for another value.
    required property int place
    required property int buttonLabels

    name: ControllerGlyphs.glyph(place, buttonLabels)
}
