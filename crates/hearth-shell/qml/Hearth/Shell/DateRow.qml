import QtQuick
import Hearth.Design
import Hearth.Shell

// The date of the clock, and its edition.
ClockRow {
    id: root

    required property ShellController shell

    text: qsTr("Date")
    value: WallClock.fullDate
    held: shell.networkSetsClock
    editing: shell.editedField !== Shell.NoField
    parts: {
        const [day, month, year] = root.shell.editedValues;
        return day === undefined ? [] : [
            {
                text: String(day),
                edited: root.shell.editedField === Shell.DayField
            },
            {
                text: Qt.locale().monthName(month - 1),
                edited: root.shell.editedField === Shell.MonthField
            },
            {
                text: String(year),
                edited: root.shell.editedField === Shell.YearField
            }
        ];
    }
}
