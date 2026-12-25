import QtQml
import QtQuick
import QtQuick.Layouts
import Hearth.Design
import Hearth.Shell

// Lays a view of the shell out at each size of a screen, and reports the text
// that its frame does not hold. It ends with the number of faults.
Item {
    id: root

    required property ShellController shell
    // The component, the one in it that tells the scene from the others, and the
    // name of the scene, for the report.
    required property string view
    required property string shows
    required property string scene
    // The sizes of the screens, as "1280x800".
    required property list<string> sizes
    // Names the interface does not choose, which alone may be elided.
    required property list<string> names

    property list<string> faults
    // The view at each size.
    property list<Item> laid
    property Item checked

    // Positioners and lists place their items before a frame is drawn, and none
    // is here.
    function lay(item) {
        if (!item.visible)
            return;
        for (const child of item.children)
            lay(child);
        if (typeof item.forceLayout === "function")
            item.forceLayout();
        // A layout places its items at once only when its size changes.
        if (item instanceof RowLayout) {
            item.width = item.implicitWidth + 1;
            item.width = undefined;
        }
    }

    function settle(view) {
        for (let pass = 0; pass < 3; ++pass)
            lay(view);
    }

    function box(item, x, y, width, height) {
        const area = item.mapToItem(root, x, y, width, height);
        return {
            left: area.x,
            top: area.y,
            right: area.x + area.width,
            bottom: area.y + area.height
        };
    }

    // Where the lines of a text are, each as high as its type style says.
    function lines(text) {
        const width = text.contentWidth;
        const height = text.lineHeightMode === Text.FixedHeight ? text.lineCount * text.lineHeight : text.contentHeight;
        const x = text.effectiveHorizontalAlignment === Text.AlignRight ? text.width - width : text.effectiveHorizontalAlignment === Text.AlignHCenter ? (text.width - width) / 2 : 0;
        const y = text.verticalAlignment === Text.AlignVCenter ? (text.height - height) / 2 : text.verticalAlignment === Text.AlignBottom ? text.height - height : 0;
        return box(text, x, y, width, height);
    }

    // Half a pixel is lost to rounding.
    function holds(outer, inner) {
        return inner.left >= outer.left - 0.5 && inner.right <= outer.right + 0.5 && inner.top >= outer.top - 0.5 && inner.bottom <= outer.bottom + 0.5;
    }

    function meet(a, b) {
        return a.left < b.right - 0.5 && b.left < a.right - 0.5 && a.top < b.bottom - 0.5 && b.top < a.bottom - 0.5;
    }

    // What a list leaves of a text: the rest is under its edge.
    function seen(text) {
        return text.clip.scrolls ? {
            left: text.at.left,
            right: text.at.right,
            top: Math.max(text.at.top, text.clip.top),
            bottom: Math.min(text.at.bottom, text.clip.bottom)
        } : text.at;
    }

    // What is left of a frame inside its edge, which focus draws on those that
    // take it.
    function inside(frame) {
        const edge = "focused" in frame ? frame.metrics.focusFrameWidth : frame.border.width;
        return box(frame, edge, edge, frame.width - 2 * edge, frame.height - 2 * edge);
    }

    // The items of a type of the shell that show under `item`.
    function shown(item, type) {
        if (!item.visible || item.opacity === 0)
            return [];
        const found = String(item).startsWith(`${type}_`) ? [item] : [];
        return found.concat(...Array.from(item.children).map(child => shown(child, type)));
    }

    function hasFocus(item) {
        return item.visible && item.opacity > 0 && (item.focused === true || Array.from(item.children).some(hasFocus));
    }

    // The texts that show under `item`, each with the frames around it, the
    // nearest first, and what a list leaves of it.
    function texts(item, frames, clip) {
        if (!item.visible || item.opacity === 0)
            return [];
        if (clip.scrolls && item.focused === true && !holds(clip, box(item, 0, 0, item.width, item.height)))
            fault(`the focus, on ${item}, is out of sight`);
        if (item instanceof Text) {
            const at = lines(item);
            if (item.text === "" || (clip.scrolls && !meet(at, clip)))
                return [];
            return [
                {
                    item: item,
                    at: at,
                    frames: frames,
                    clip: clip
                }
            ];
        }
        if (item instanceof Rectangle)
            frames = [item, ...frames];
        if (item.clip) {
            const area = box(item, 0, 0, item.width, item.height);
            // A list scrolls what is under it.
            const scrolls = item instanceof Flickable;
            const sideways = scrolls && item.contentWidth > item.width;
            clip = {
                left: area.left,
                right: area.right,
                top: scrolls ? Math.max(clip.top, area.top) : area.top,
                bottom: scrolls ? Math.min(clip.bottom, area.bottom) : area.bottom,
                scrolls: scrolls,
                sideways: sideways
            };
        }
        let found = [];
        for (const child of item.children)
            found = found.concat(texts(child, frames, clip));
        return found;
    }

    // Whether what an elided text loses is of a name: no word follows it.
    function cutsName(text) {
        return names.some(name => text.includes(name) && !/\p{L}/u.test(text.split(name).pop()));
    }

    function fault(what) {
        faults.push(`${scene}, ${checked.width}x${checked.height}, x${shell.uiScale.toFixed(2)}: ${what}`);
    }

    function check(view) {
        checked = view;
        const report = (text, what) => fault(`“${text.item.text}” ${what}`);
        const named = shown(view, shows);
        if (named.length === 0)
            fault(`${shows} does not show`);
        if (named.some(item => item.showsFocus === true && !hasFocus(item)))
            fault(`${shows} shows no focus`);
        for (const card of shown(view, "DialogCard")) {
            const at = box(card, 0, 0, card.width, card.height);
            const hints = shown(card.parent, "HintBar").map(bar => box(bar, 0, 0, bar.width, bar.height));
            if (at.top < 0 || at.bottom > Math.min(view.height, ...hints.map(bar => bar.top)))
                fault("the card runs under its hints, or off the screen");
        }
        const all = texts(view, [], {
            left: 0,
            top: 0,
            right: view.width,
            bottom: view.height
        });
        if (all.length === 0)
            fault("no text shows");
        for (const text of all) {
            // A text beside a frame, as the label under a round button, is not in it.
            text.around = text.frames.filter(frame => frame !== view && meet(box(frame, 0, 0, frame.width, frame.height), text.at));
            if (text.item.truncated && !cutsName(text.item.text))
                report(text, "is cut short");
            if (text.item.elide === Text.ElideNone && text.item.contentWidth > text.item.width + 0.5)
                report(text, "is wider than its place");
            const clipped = text.clip.sideways ? {
                left: text.at.left,
                right: text.at.right,
                top: text.clip.top,
                bottom: text.clip.bottom
            } : text.clip.scrolls ? {
                left: text.clip.left,
                right: text.clip.right,
                top: text.at.top,
                bottom: text.at.bottom
            } : text.clip;
            // The rows and the grid of tiles run past the edge of the screen.
            if (!text.frames.some(frame => frame instanceof GameTile) && !holds(clipped, text.at))
                report(text, "is clipped, or off the screen");
            if (text.around.some(frame => !holds(inside(frame), text.at)))
                report(text, "overflows its frame");
        }
        all.forEach((text, i) => {
            for (const other of all.slice(i + 1)) {
                if (other.around[0] === text.around[0] && meet(seen(text), seen(other)))
                    report(text, `runs over “${other.item.text}”`);
            }
        });
        // A size that depends on itself would change for ever.
        lay(view);
        for (const text of all) {
            const at = lines(text.item);
            if (!holds(at, text.at) || !holds(text.at, at))
                report(text, "does not settle");
        }
    }

    Component.onCompleted: {
        if (!Qt.fontFamilies().includes(Tokens.fontFamily)) {
            console.error(`${Tokens.fontFamily} is not installed: see image/typeface/README.md`);
            Qt.exit(1);
            return;
        }
        // As before any screen opens.
        Motion.reduced = shell.reducedMotion;
        const component = Qt.createComponent("Hearth.Shell", view);
        for (const size of sizes) {
            const [pixels, millimetres] = size.split("@");
            const [width, height] = pixels.split("x").map(Number);
            const properties = {
                shell: shell,
                width: width,
                height: height,
                panelHeight: Number(millimetres?.split("x")[1] ?? 0)
            };
            // As once its window shows.
            if (["QuickAccess", "NoController", "ProgramKeyboard"].includes(view))
                properties.mapped = true;
            const item = component.createObject(root, properties);
            if (item === null) {
                console.error(component.errorString());
                Qt.exit(1);
                return;
            }
            settle(item);
            laid.push(item);
        }
        entered.start();
    }

    // Lists follow their focus at the next turn, and notices fade in.
    Timer {
        id: entered

        interval: root.view === "NoticeLayer" ? 2 * Tokens.durationBase : 0
        onTriggered: {
            for (const item of root.laid) {
                root.settle(item);
                root.check(item);
            }
            for (const fault of root.faults)
                console.error(fault);
            Qt.exit(root.faults.length);
        }
    }
}
