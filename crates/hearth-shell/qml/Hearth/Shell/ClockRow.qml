import QtQuick
import Hearth.Design

// A row of the clock, whose value is edited in place.
Item {
    id: row

    required property Metrics metrics
    property alias text: atRest.text
    property alias value: atRest.value
    property alias parts: edited.parts
    property bool focused: false
    property bool editing: false
    // Whether the network's time sets it, and the player does not.
    property bool held: false

    height: (edited.visible ? edited : atRest).implicitHeight

    MenuRow {
        id: atRest

        width: row.width
        metrics: row.metrics
        cycles: false
        focused: row.focused
        held: row.held
        visible: !edited.visible
    }

    EditedRow {
        id: edited

        width: row.width
        metrics: row.metrics
        text: atRest.text
        visible: row.focused && row.editing
    }
}
