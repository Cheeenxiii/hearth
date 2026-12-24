import Hearth.Design

// The controller button that presses a key of the on-screen keyboard; no
// drawing for a key without a button.
ControllerGlyph {
    required property int kind

    place: {
        switch (kind) {
        case TextEntryView.BackspaceKey:
            return Controller.LeftButton;
        case TextEntryView.SpaceKey:
        case TextEntryView.ColonKey:
            return Controller.TopButton;
        case TextEntryView.LeftKey:
            return Controller.L1Button;
        case TextEntryView.RightKey:
            return Controller.R1Button;
        case TextEntryView.ShiftKey:
            return Controller.L2Button;
        case TextEntryView.PageKey:
            return Controller.R2Button;
        case TextEntryView.DoneKey:
        case TextEntryView.EnterKey:
            return Controller.StartButton;
        default:
            return -1;
        }
    }
}
