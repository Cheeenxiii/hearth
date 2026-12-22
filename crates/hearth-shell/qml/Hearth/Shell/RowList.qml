import QtQuick
import Hearth.Design
import Hearth.Shell

// The rows of a list, placed by the caller at `tops`. When they do not fit
// they scroll by whole rows, the focused one with one row of context on each
// side.
Flickable {
    id: root

    required property Metrics metrics
    required property ShellController shell
    // Where each row starts.
    required property list<real> tops
    // Where the scroll may stop for each row: above it, at its header, if it
    // has one.
    property list<real> stops: tops
    required property int focusIndex
    // Under the last row.
    property real endRoom: 0
    property real scroll: 0

    function followFocus() {
        const last = tops.length - 1;
        if (focusIndex < 0 || focusIndex > last)
            return;
        const stopFor = bottom => stops.find(stop => stop >= bottom - height) ?? stops[last];
        const below = focusIndex < last ? tops[focusIndex + 1] + metrics.rowHeight : contentHeight;
        const above = stops[Math.max(0, focusIndex - 1)];
        scroll = Math.min(Math.max(scroll, stopFor(below)), stopFor(contentHeight), above);
    }

    onFocusIndexChanged: followFocus()
    onTopsChanged: followFocus()
    onHeightChanged: followFocus()

    clip: true
    interactive: false
    contentHeight: tops.length > 0 ? tops[tops.length - 1] + metrics.rowHeight + endRoom : 0
    contentY: scroll

    Behavior on scroll {
        enabled: !root.shell.reducedMotion

        SpringAnimation {
            spring: Tokens.scrollSpring
            damping: Tokens.scrollDamping
        }
    }
}
