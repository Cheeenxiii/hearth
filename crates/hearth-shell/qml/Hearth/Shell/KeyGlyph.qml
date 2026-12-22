import Hearth.Shell

// The controller button that presses a key of the on-screen keyboard; no
// drawing for a key without a button.
ControllerGlyph {
    required property int kind

    place: {
        switch (kind) {
        case TextEntryView.BackspaceKey:
            return Shell.LeftButton;
        case TextEntryView.SpaceKey:
            return Shell.TopButton;
        case TextEntryView.LeftKey:
            return Shell.L1Button;
        case TextEntryView.RightKey:
            return Shell.R1Button;
        case TextEntryView.ShiftKey:
            return Shell.L2Button;
        case TextEntryView.PageKey:
            return Shell.R2Button;
        case TextEntryView.DoneKey:
            return Shell.StartButton;
        default:
            return -1;
        }
    }
}
