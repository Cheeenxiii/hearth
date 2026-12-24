import QtQuick
import Hearth.Design
import Hearth.Shell

// Tells the shell of the first finger down in a window: only that one acts,
// and it counts as activity. Over what the window shows, which would take the
// finger from it, and through which it goes on.
Item {
    id: root

    required property ShellController shell
    // Where it landed, in the window.
    property point landed

    // Whether it may scroll `item`, on which it landed.
    function scrolls(item) {
        return shell.touchActs && item.contains(item.mapFromItem(root, landed));
    }

    anchors.fill: parent
    z: 1

    Connections {
        target: root.shell

        function onTouchActsChanged() {
            if (!root.shell.touchActs)
                Motion.touched = false;
        }
    }

    PointHandler {
        acceptedDevices: PointerDevice.TouchScreen
        onActiveChanged: {
            if (active) {
                root.landed = point.pressPosition;
                root.shell.touchLanded(point.id);
            }
            Motion.touched = active && root.shell.touchActs;
        }
    }
}
