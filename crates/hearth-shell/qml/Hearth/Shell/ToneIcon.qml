import QtQuick
import Hearth.Design
import Hearth.Shell

// An icon whose colour says how good or bad its news is.
Icon {
    id: root

    // A Shell.Tone.
    required property int tone
    // The colour of news that is neither, that of the text beside the icon.
    property color neutral: Tokens.textPrimary

    color: {
        switch (tone) {
        case Shell.SuccessTone:
            return Tokens.success;
        case Shell.WarningTone:
            return Tokens.warning;
        case Shell.DangerTone:
            return Tokens.danger;
        default:
            return root.neutral;
        }
    }
}
