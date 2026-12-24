import QtQuick
import Hearth.Shell

// Tells the shell of the first finger down in a window: only that one acts,
// and it counts as activity. Over what the window shows, which would take the
// finger from it, and through which it goes on.
Item {
    id: root

    required property ShellController shell

    anchors.fill: parent
    z: 1

    PointHandler {
        acceptedDevices: PointerDevice.TouchScreen
        onActiveChanged: if (active)
            root.shell.touchLanded(point.id)
    }
}
