import QtQuick
import Hearth.Design
import Hearth.Shell

// The time of the clock, and its edition.
ClockRow {
    id: root

    required property ShellController shell

    text: qsTr("Time")
    value: WallClock.time
    held: shell.networkSetsClock
    editing: shell.editedField !== Shell.NoField
    parts: {
        const [, , , hour, minute] = root.shell.editedValues;
        if (hour === undefined)
            return [];
        const twelve = root.shell.twelveHour;
        const time = [
            {
                text: twelve ? String((hour + 11) % 12 + 1) : String(hour).padStart(2, "0"),
                edited: root.shell.editedField === Shell.HourField
            },
            {
                text: ":",
                edited: false
            },
            {
                text: String(minute).padStart(2, "0"),
                edited: root.shell.editedField === Shell.MinuteField
            }
        ];
        return twelve ? [...time,
            {
                text: hour < 12 ? Qt.locale().amText : Qt.locale().pmText,
                edited: false
            }
        ] : time;
    }
}
