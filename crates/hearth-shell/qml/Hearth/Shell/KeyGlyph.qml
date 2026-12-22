import QtQuick
import Hearth.Shell

// The controller button that presses a key of the on-screen keyboard, named
// in text until the button glyphs are vendored, as in HintBar. Empty for a
// key without a button.
UiText {
    id: root

    required property int kind
    required property int buttonLabels

    // X is the west face button and Y the north one, whatever is printed.
    function buttonName(kind) {
        const playStation = buttonLabels === Shell.PlayStation;
        const nintendo = buttonLabels === Shell.Nintendo;
        const xbox = buttonLabels === Shell.Xbox;
        switch (kind) {
        case TextEntryView.BackspaceKey:
            return playStation ? qsTr("Square") : nintendo ? "Y" : "X";
        case TextEntryView.SpaceKey:
            return playStation ? qsTr("Triangle") : nintendo ? "X" : "Y";
        case TextEntryView.LeftKey:
            return nintendo ? "L" : xbox ? "LB" : "L1";
        case TextEntryView.RightKey:
            return nintendo ? "R" : xbox ? "RB" : "R1";
        case TextEntryView.ShiftKey:
            return nintendo ? "ZL" : xbox ? "LT" : "L2";
        case TextEntryView.PageKey:
            return nintendo ? "ZR" : xbox ? "RT" : "R2";
        case TextEntryView.DoneKey:
            return nintendo ? "+" : playStation ? qsTr("Options") : qsTr("Menu");
        default:
            return "";
        }
    }

    textStyle: UiText.Caption
    text: buttonName(kind)
}
