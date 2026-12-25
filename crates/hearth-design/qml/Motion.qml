pragma Singleton

import QtQuick

// What every element that moves follows. The program sets it, from its settings
// and from what the player presses.
QtObject {
    // Whether the interface fades where it would move.
    property bool reduced: false

    // Whether a finger that may act is down.
    property bool touched: false

    // The focused element was pressed, and acts.
    signal pressed
}
