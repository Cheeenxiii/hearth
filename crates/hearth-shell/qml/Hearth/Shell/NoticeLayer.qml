pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Notices, top right of the primary output, newest on top, all as wide as the
// widest. The window never takes focus. A notice that goes fades out; once
// the last one has, `cleared` lets the host hide the window.
Item {
    id: root

    required property ShellController shell

    signal cleared

    // Brings the shown notices in line with the controller's, keyed by the
    // subject, so that a notice whose subject stays changes its text in
    // place.
    function sync() {
        const notices = shell.notices;
        for (let i = shown.count - 1; i >= 0; --i) {
            if (!notices.some(notice => notice.subject === shown.get(i).subject))
                shown.remove(i);
        }
        notices.forEach((notice, i) => {
            let at = -1;
            for (let j = 0; j < shown.count; ++j) {
                if (shown.get(j).subject === notice.subject)
                    at = j;
            }
            if (at < 0) {
                shown.insert(i, {
                    subject: notice.subject,
                    kind: notice.kind,
                    noticeClass: notice.noticeClass,
                    name: notice.name,
                    count: notice.count,
                    others: notice.others
                });
                return;
            }
            if (at !== i)
                shown.move(at, i, 1);
            shown.setProperty(i, "kind", notice.kind);
            shown.setProperty(i, "noticeClass", notice.noticeClass);
            shown.setProperty(i, "name", notice.name);
            shown.setProperty(i, "count", notice.count);
            shown.setProperty(i, "others", notice.others);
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
        uiScale: root.shell.uiScale
    }

    ListModel {
        id: shown
    }

    ListView {
        id: list

        // Left of the HOME menu while it is open.
        readonly property real rightEdge: root.width - (root.shell.screen === Shell.HomeMenu ? metrics.overlayPanelWidth + metrics.space4 : metrics.marginX)

        x: rightEdge - width
        y: metrics.marginTop
        width: {
            let widest = 0;
            for (const slot of contentItem.children) {
                if (slot.natural !== undefined)
                    widest = Math.max(widest, slot.natural);
            }
            return widest;
        }
        height: root.height - y
        interactive: false
        spacing: metrics.space2
        model: shown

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
                from: root.shell.reducedMotion ? 0 : -metrics.space3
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
                duration: root.shell.reducedMotion ? 0 : Tokens.durationBase
                easing.type: Tokens.easingMove
            }
        }

        delegate: Item {
            id: slot

            required property int kind
            required property int noticeClass
            required property string name
            required property int count
            required property int others

            readonly property string iconName: {
                switch (kind) {
                case Shell.NowOnThisScreen:
                case Shell.NowOnExternalScreen:
                case Shell.NowOnDisplay:
                case Shell.SwitchFailed:
                    return "monitor";
                case Shell.ControllerDisconnected:
                    return "game-controller";
                case Shell.NotSavedStorageFull:
                    return "hard-drive";
                case Shell.GamesToImport:
                case Shell.NoGamesFound:
                case Shell.DriveRemoved:
                case Shell.RemovedDuringImport:
                case Shell.ImportFinished:
                case Shell.NotEnoughSpace:
                case Shell.NothingSelected:
                case Shell.WaitForImport:
                    return "download-simple";
                default:
                    return noticeClass === Shell.WarningNotice ? "warning" : "warning-circle";
                }
            }

            readonly property real natural: Math.min(metrics.noticeMaxWidth, list.rightEdge - metrics.marginX, sentence.implicitWidth + icon.width + row.spacing + 2 * metrics.space4)

            width: list.width
            height: notice.height

            Rectangle {
                id: notice

                width: parent.width
                height: Math.max(metrics.noticeHeight, sentence.height + 2 * metrics.space3)
                radius: metrics.radiusMedium
                color: Tokens.bgElevated

                Row {
                    id: row

                    anchors.verticalCenter: parent.verticalCenter
                    x: metrics.space4
                    spacing: metrics.space3

                    Item {
                        id: icon

                        anchors.verticalCenter: parent.verticalCenter
                        width: metrics.iconSize
                        height: width

                        Icon {
                            visible: !player.visible
                            size: metrics.iconSize
                            name: slot.iconName
                            color: slot.noticeClass === Shell.FailureNotice ? Tokens.danger : slot.noticeClass === Shell.WarningNotice ? Tokens.warning : Tokens.textPrimary
                        }

                        PlayerDot {
                            id: player

                            visible: slot.kind === Shell.ControllerConnected
                            anchors.centerIn: parent
                            metrics: metrics
                            player: slot.count
                        }
                    }

                    UiText {
                        id: sentence

                        anchors.verticalCenter: parent.verticalCenter
                        width: notice.width - icon.width - row.spacing - 2 * metrics.space4
                        metrics: metrics
                        textStyle: UiText.Label
                        wrapMode: Text.Wrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        text: Strings.notice(slot.kind, slot.name, slot.count, slot.others)
                    }
                }
            }
        }
    }
}
