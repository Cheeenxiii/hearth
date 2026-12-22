import QtQml
import QtQuick
import QtQuick.Layouts
import Hearth.Shell

// Lays a view of the shell out at each size of a screen, and reports the text
// that its frame does not hold. It ends with the number of faults.
Item {
    id: root

    required property ShellController shell
    // The component, and what it shows, for the report.
    required property string view
    required property string scene
    // The sizes of the screens, as "1280x800".
    required property list<string> sizes
    // Names the interface does not choose, which alone may be elided.
    required property list<string> names

    property list<string> faults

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

    // What is left of a frame inside its edge, which focus draws on those that
    // take it.
    function inside(frame) {
        const edge = "focused" in frame ? frame.metrics.focusFrameWidth : frame.border.width;
        return box(frame, edge, edge, frame.width - 2 * edge, frame.height - 2 * edge);
    }

    // The texts that show under `item`, each with the frames around it, the
    // nearest first, and what a list leaves of it.
    function texts(item, frames, clip) {
        if (!item.visible || item.opacity === 0)
            return [];
        if (item instanceof Text) {
            const at = lines(item);
            if (item.text === "" || !meet(at, clip))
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
            clip = {
                left: area.left,
                right: area.right,
                top: scrolls ? Math.max(clip.top, area.top) : area.top,
                bottom: scrolls ? Math.min(clip.bottom, area.bottom) : area.bottom,
                scrolls: scrolls
            };
        }
        let found = [];
        for (const child of item.children)
            found = found.concat(texts(child, frames, clip));
        return found;
    }

    function check(view, size) {
        const report = (text, fault) => faults.push(`${scene}, ${size}, x${shell.uiScale.toFixed(2)}: “${text.item.text}” ${fault}`);
        const all = texts(view, [], {
            left: 0,
            top: 0,
            right: view.width,
            bottom: view.height
        });
        for (const text of all) {
            // A text beside a frame, as the label under a round button, is not in it.
            text.around = text.frames.filter(frame => frame !== view && meet(box(frame, 0, 0, frame.width, frame.height), text.at));
            if (text.item.truncated && !names.some(name => text.item.text.includes(name)))
                report(text, "is cut short");
            const clipped = text.clip.scrolls ? {
                left: text.clip.left,
                right: text.clip.right,
                top: text.at.top,
                bottom: text.at.bottom
            } : text.clip;
            // The rows and the grid of tiles run past the edge of the screen.
            if (!(text.around[0] instanceof GameTile) && !holds(clipped, text.at))
                report(text, "is clipped, or off the screen");
            if (text.around.some(frame => !holds(inside(frame), text.at)))
                report(text, "overflows its frame");
        }
        all.forEach((text, i) => {
            for (const other of all.slice(i + 1)) {
                if (other.around[0] === text.around[0] && meet(text.at, other.at))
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
        const component = Qt.createComponent("Hearth.Shell", view);
        const item = component.createObject(root, {
            shell: shell
        });
        if (item === null) {
            console.error(component.errorString());
            Qt.exit(1);
            return;
        }
        // The host opens the panel of the HOME menu once its window shows.
        if ("mapped" in item)
            item.mapped = true;
        for (const size of sizes) {
            [item.width, item.height] = size.split("x").map(Number);
            for (let pass = 0; pass < 3; ++pass)
                lay(item);
            check(item, size);
        }
        for (const fault of faults)
            console.error(fault);
        Qt.exit(faults.length);
    }
}
