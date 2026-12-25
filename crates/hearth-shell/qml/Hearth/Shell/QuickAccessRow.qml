import QtQuick
import Hearth.Design
import Hearth.Shell

// An entry of quick access as a row: a level to adjust, a value, a switch or an
// action.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // A Shell.MenuEntry.
    required property int entry
    required property string icon
    required property string text
    required property bool isLevel
    // How high, for a level.
    required property int level
    property bool focused: false

    height: (isLevel ? levelRow : menuRow).implicitHeight

    MenuRow {
        id: menuRow

        visible: !root.isLevel
        width: parent.width
        metrics: root.metrics
        text: root.text
        icon: root.icon
        value: root.entry === Shell.ScreenRow ? Strings.displayMode(root.shell.screenChoice) : ""
        valueMaxWidth: root.metrics.panelValueMaxWidth
        toggles: root.entry === Shell.AirplaneEntry
        on: root.shell.airplaneMode
        held: root.shell.requestPending
        focused: root.focused
    }

    LevelRow {
        id: levelRow

        visible: root.isLevel
        width: parent.width
        metrics: root.metrics
        icon: root.icon
        level: root.level
        muted: root.entry === Shell.VolumeRow && root.shell.muted
        focused: root.focused
    }
}
