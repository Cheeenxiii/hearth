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
    readonly property string size: sizes[shot % sizes.length]
    readonly property string name: page.split("/").pop().replace(/\.qml$/, "").toLowerCase()

    function reads(item: Item): bool {
        return item instanceof Image && item.status === Image.Loading || Array.from(item.children).some(reads);
    }

    function show(): void {
        if (page === "") {
            Qt.exit(0);
            return;
        }
        [width, height] = size.split("x").map(Number);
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
        canvas.grabToImage(result => {
            const file = `${out}${name}-${size}.png`;
            if (!result.saveToFile(Qt.url(file))) {
                console.error(`${file} could not be written`);
                Qt.exit(1);
                return;
            }
            frame.source = "";
            shot += 1;
            show();
        }, Qt.size(width, height));
    }

    visible: true
    color: Tokens.bgBase

    Component.onCompleted: {
        if (!Qt.fontFamilies().includes(Tokens.fontFamily)) {
            console.error(`${Tokens.fontFamily} is not installed: see image/typeface/README.md`);
            Qt.exit(1);
            return;
        }
        Motion.reduced = true;
        show();
    }

    Metrics {
        id: metrics

        viewHeight: root.height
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
