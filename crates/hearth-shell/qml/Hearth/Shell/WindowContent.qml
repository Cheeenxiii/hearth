import QtQuick
import Hearth.Design
import Hearth.Shell

// What a ShellWindow shows once the library is open.
Item {
    required property ShellController shell
    // Of the panel it is on, in millimetres; 0 on an external screen.
    property real panelHeight: Panels.height(Screen.name, shell.builtInPanels)
    // Whether everything it first shows is loaded.
    property bool ready: true
    property alias finger: firstFinger

    FirstFinger {
        id: firstFinger

        shell: parent.shell
    }
}
