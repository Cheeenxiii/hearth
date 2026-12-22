import QtQuick
import Hearth.Design
import Hearth.Shell

// The rows of a list, placed by the caller at the `top` of each place. When
// they do not fit they scroll by whole rows, the focused one with one row of
// context on each side. The scroll stops for each row at the `stop` of its
// place: its top, or that of the header above it.
Flickable {
    id: root

    required property Metrics metrics
    required property ShellController shell
    // A `{ top, stop }` for each row.
    required property var places
    required property int focusIndex
    // Under the last row.
    property real endRoom: 0
    // Where the scroll settles.
    property real target: 0
    property real scroll: target

    function listEnd() {
        return places.length > 0 ? places[places.length - 1].top + metrics.rowHeight + endRoom : 0;
    }

    function followFocus() {
        const last = places.length - 1;
        if (focusIndex < 0 || focusIndex > last)
            return;
        const stopFor = end => (places.find(place => place.stop >= end - height) ?? places[last]).stop;
        const below = focusIndex < last ? places[focusIndex + 1].top + metrics.rowHeight : listEnd();
        const above = places[Math.max(0, focusIndex - 1)].stop;
        target = Math.min(Math.max(target, stopFor(below)), stopFor(listEnd()), above);
    }

    onFocusIndexChanged: followFocus()
    onPlacesChanged: followFocus()
    onHeightChanged: followFocus()

    clip: true
    interactive: false
    contentHeight: listEnd()
    contentY: scroll

    Behavior on scroll {
        enabled: root.visible && !root.shell.reducedMotion

        SpringAnimation {
            spring: Tokens.scrollSpring
            damping: Tokens.scrollDamping
        }
    }
}
