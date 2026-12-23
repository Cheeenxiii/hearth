pragma Singleton

import QtQuick

// What every element that moves follows. The home window, which lives as long
// as the shell, relays it from the controller.
QtObject {
    // Whether the interface fades where it would move.
    property bool reduced: false

    // The focused element was pressed, and acts.
    signal pressed
}
