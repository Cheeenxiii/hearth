import QtQuick
import Hearth.Design
import Hearth.Shell

// Which screens are on beside an external display; nothing while there is no
// choice of screens.
Icon {
    required property Metrics metrics
    // A Shell.DisplayMode.
    required property int mode

    visible: mode !== Shell.NoChoice
    size: metrics.iconSize
    name: {
        switch (mode) {
        case Shell.ThisScreen:
            return "device-tablet";
        case Shell.BothScreens:
            return "devices";
        default:
            return "monitor";
        }
    }
    color: Tokens.textPrimary
}
