import Hearth.Shell

// The controller button that presses a key of the on-screen keyboard;
// nothing for a key without a button.
ControllerGlyph {
    required property int kind

    button: {
        switch (kind) {
        case TextEntryView.BackspaceKey:
            return HintBar.Context;
        case TextEntryView.SpaceKey:
            return HintBar.Action;
        case TextEntryView.LeftKey:
            return HintBar.L1;
        case TextEntryView.RightKey:
            return HintBar.R1;
        case TextEntryView.ShiftKey:
            return HintBar.L2;
        case TextEntryView.PageKey:
            return HintBar.R2;
        case TextEntryView.DoneKey:
            return HintBar.Menu;
        default:
            return -1;
        }
    }
}
