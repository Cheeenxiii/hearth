import QtQuick
import Hearth.Design

// The rows of a list, one under the other at their own heights, each at the
// `top` of its place. When they do not fit they scroll by whole rows, the
// focused one with one row of context on each side when there is room. The
// scroll stops for each row at the `stop` of its place: its top, or that of the
// header above it.
Flickable {
    id: root

    required property Metrics metrics
    required property int focusIndex
    // The rows, in order; one may have a `gapAbove`, a `headerHeight` and a `footerHeight`.
    readonly property var items: Array.from(contentItem.children).filter(item => !(item instanceof Repeater))
    // A `{ top, bottom, stop }` for each row.
    property var places: {
        let end = 0;
        return items.map(item => {
            const stop = end + (item.gapAbove ?? 0);
            const top = stop + (item.headerHeight ?? 0);
            end = top + item.height + (item.footerHeight ?? 0);
            return {
                top: top,
                bottom: end,
                stop: stop
            };
        });
    }
    // Under the last row.
    property real endRoom: 0
    property real scroll: 0

    // Where a row of `items` goes.
    function topOf(item) {
        return places[items.indexOf(item)]?.top ?? 0;
    }

    function listEnd() {
        return places.length > 0 ? places[places.length - 1].bottom + endRoom : 0;
    }

    function followFocus() {
        const last = places.length - 1;
        if (focusIndex < 0 || focusIndex > last)
            return;
        // The first stop from which the list shows down to `end`.
        const stopFor = end => (places.find(place => place.stop >= end - height) ?? places[last]).stop;
        const below = focusIndex < last ? places[focusIndex + 1].bottom : listEnd();
        const above = places[Math.max(0, focusIndex - 1)].stop;
        const withContext = Math.min(Math.max(scroll, stopFor(below)), stopFor(listEnd()), above);
        // A row higher than the list shows from its start.
        const whole = Math.min(stopFor(places[focusIndex].bottom), places[focusIndex].stop);
        scroll = Math.max(withContext, whole);
    }

    onFocusIndexChanged: followFocus()
    // Once all the rows are there.
    onPlacesChanged: Qt.callLater(followFocus)
    onHeightChanged: followFocus()

    clip: true
    interactive: false
    contentHeight: listEnd()
    // The stops alone bound the scroll: the last one may leave some room under
    // the last row, which the Flickable would take back.
    bottomMargin: listEnd()
    contentY: scroll

    Behavior on scroll {
        enabled: !Motion.reduced

        SpringAnimation {
            spring: Tokens.scrollSpring
            damping: Tokens.scrollDamping
        }
    }
}
