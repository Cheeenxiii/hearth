import QtQuick
import Hearth.Shell

// What a ShellWindow shows once the library is open.
Item {
    required property ShellController shell
    // Whether everything it first shows is loaded.
    property bool ready: true
}
