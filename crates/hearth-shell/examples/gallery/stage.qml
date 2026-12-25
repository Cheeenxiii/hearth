pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Window
import Hearth.Design
import Hearth.Shell

// Shows each page at each size, one after the other, and keeps a picture of it.
Window {
    id: root

    required property ShellController shell
    // The address of the directory of the pictures.
    required property string out
    required property list<string> sizes
    // The addresses of the pages.
    required property list<string> pages

    property int shot: 0
    readonly property string page: pages[Math.floor(shot / sizes.length)] ?? ""
    // Its pixels, then, for a built-in panel, its millimetres.
    readonly property list<string> size: sizes[shot % sizes.length].split("@")
    readonly property string name: page.split("/").pop().replace(/\.qml$/, "").toLowerCase()

    function reads(item: Item): bool {
        return item instanceof Image && item.status === Image.Loading || Array.from(item.children).some(reads);
    }

    // An icon that the design system does not have draws nothing and says nothing.
    function unknownIcon(item: Item): string {
        if (item instanceof Icon && item.name !== "" && item.path === "")
            return item.name;
        return Array.from(item.children).reduce((found, child) => found || unknownIcon(child), "");
    }

    function fail(reason: string): void {
        console.error(reason);
        Qt.exit(1);
    }

    function show(): void {
        if (page === "") {
            Qt.exit(0);
            return;
        }
        [width, height] = size[0].split("x").map(Number);
        frame.setSource(page, {
            metrics: metrics,
            shell: shell
        });
        if (frame.status !== Loader.Ready) {
            Qt.exit(1);
            return;
        }
        settled.restart();
    }

    function keep(): void {
        const icon = unknownIcon(frame);
        if (icon !== "") {
            fail(`${page}: no icon is called ${icon}`);
            return;
        }
        const taken = canvas.grabToImage(result => {
            const file = `${out}${name}-${size[0]}.png`;
            if (!result.saveToFile(Qt.url(file))) {
                fail(`${file} could not be written`);
                return;
            }
            frame.source = "";
            shot += 1;
            show();
        }, Qt.size(width, height));
        if (!taken)
            fail(`${page} could not be drawn`);
    }

    visible: true
    color: Tokens.bgBase

    Component.onCompleted: {
        if (!Qt.fontFamilies().includes(Tokens.fontFamily)) {
            fail(`${Tokens.fontFamily} is not installed: see image/typeface/README.md`);
            return;
        }
        Motion.reduced = true;
        show();
    }

    Metrics {
        id: metrics

        viewWidth: root.width
        viewHeight: root.height
        panelHeight: Number(root.size[1]?.split("x")[1] ?? 0)
        uiScale: root.shell.uiScale
    }

    Rectangle {
        id: canvas

        anchors.fill: parent
        color: Tokens.bgBase

        Loader {
            id: frame

            anchors.fill: parent
        }
    }

    // Pictures are read aside, and lists follow their focus at the next turn.
    Timer {
        id: settled

        interval: Tokens.durationSlow
        onTriggered: root.reads(frame) ? restart() : root.keep()
    }
}
