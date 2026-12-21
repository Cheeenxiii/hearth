pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Notices, top centre of the primary output, newest on top; while the HOME
// menu's panel is open, centred on the part of the output beside it. The
// window never takes focus. A notice that goes fades out; once the last one
// has, `cleared` lets the host hide the window.
Item {
    id: root

    required property ShellController shell
    readonly property bool panelOpen: shell.screen === Shell.HomeMenu

    signal cleared

    // Brings the shown notices in line with the controller's, keyed by the
    // game they are about (-1 for the console), so that a notice whose
    // subject stays changes its text in place.
    function sync() {
        const notices = shell.notices;
        for (let i = shown.count - 1; i >= 0; --i) {
            if (!notices.some(notice => notice.game === shown.get(i).game))
                shown.remove(i);
        }
        notices.forEach((notice, i) => {
            let at = -1;
            for (let j = 0; j < shown.count; ++j) {
                if (shown.get(j).game === notice.game)
                    at = j;
            }
            if (at < 0) {
                shown.insert(i, {
                    game: notice.game,
                    kind: notice.kind
                });
                return;
            }
            if (at !== i)
                shown.move(at, i, 1);
            shown.setProperty(i, "kind", notice.kind);
        });
    }

    Component.onCompleted: sync()

    Connections {
        target: root.shell

        function onNoticesChanged() {
            root.sync();
        }
    }

    Metrics {
        id: metrics

        viewHeight: root.height
        // The "Interface size" setting, Standard until settings exist.
        uiScale: 1
    }

    ListModel {
        id: shown
    }

    ListView {
        id: list

        readonly property real left: root.panelOpen ? metrics.overlayPanelWidth : 0

        x: left + (root.width - left - width) / 2
        y: metrics.marginTop
        width: metrics.noticeMaxWidth
        height: root.height - y
        interactive: false
        spacing: metrics.space2
        model: shown

        Behavior on x {
            NumberAnimation {
                duration: Tokens.durationBase
                easing.type: Tokens.easingMove
            }
        }

        add: Transition {
            NumberAnimation {
                property: "opacity"
                from: 0
                to: 1
                duration: Tokens.durationBase
                easing.type: Tokens.easingEnter
            }
            NumberAnimation {
                property: "y"
                from: -metrics.space3
                duration: Tokens.durationBase
                easing.type: Tokens.easingEnter
            }
        }
        remove: Transition {
            SequentialAnimation {
                NumberAnimation {
                    property: "opacity"
                    to: 0
                    duration: Tokens.durationBase
                    easing.type: Tokens.easingExit
                }
                ScriptAction {
                    script: {
                        if (shown.count === 0)
                            root.cleared();
                    }
                }
            }
        }
        displaced: Transition {
            NumberAnimation {
                property: "y"
                duration: Tokens.durationBase
                easing.type: Tokens.easingMove
            }
        }

        delegate: Item {
            id: slot

            required property int game
            required property int kind

            width: list.width
            height: notice.height

            Rectangle {
                id: notice

                anchors.horizontalCenter: parent.horizontalCenter
                width: Math.min(metrics.noticeMaxWidth, sentence.implicitWidth + icon.width + row.spacing + 2 * metrics.space4)
                height: Math.max(metrics.noticeHeight, sentence.height + 2 * metrics.space3)
                radius: metrics.radiusMedium
                color: Tokens.bgElevated

                Row {
                    id: row

                    anchors.verticalCenter: parent.verticalCenter
                    x: metrics.space4
                    spacing: metrics.space3

                    // Every notice so far reports a failure: tone danger.
                    Icon {
                        id: icon

                        anchors.verticalCenter: parent.verticalCenter
                        size: metrics.iconSize
                        source: "qrc:/assets/material-symbols/warning.svg"
                        color: Tokens.danger
                    }

                    UiText {
                        id: sentence

                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.min(implicitWidth, metrics.noticeMaxWidth - icon.width - row.spacing - 2 * metrics.space4)
                        metrics: metrics
                        textStyle: UiText.Label
                        wrapMode: Text.Wrap
                        maximumLineCount: 2
                        text: Strings.notice(slot.kind, slot.game >= 0 ? root.shell.titleName(slot.game) : "")
                    }
                }
            }
        }
    }
}
