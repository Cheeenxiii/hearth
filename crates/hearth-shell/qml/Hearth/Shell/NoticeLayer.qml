pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Notices, top right of the primary output, newest on top, all as wide as the
// widest, and the level indicator, which replaces them while it shows. The
// window never takes focus. A notice that goes fades out, as the indicator
// does; once nothing shows, `cleared` lets the host hide the window.
Item {
    id: root

    required property ShellController shell

    signal cleared

    // A nudge of the indicator still fading in, which plays once it is seen.
    property int nudgeOwed: -1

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
                    tone: notice.tone,
                    name: notice.name,
                    app: notice.app,
                    count: notice.count,
                    others: notice.others
                });
                return;
            }
            if (at !== i)
                shown.move(at, i, 1);
            shown.setProperty(i, "kind", notice.kind);
            shown.setProperty(i, "tone", notice.tone);
            shown.setProperty(i, "name", notice.name);
            shown.setProperty(i, "app", notice.app);
            shown.setProperty(i, "count", notice.count);
            shown.setProperty(i, "others", notice.others);
        });
    }

    function clearIfEmpty() {
        if (shown.count === 0 && list.slots === 0 && indicator.opacity === 0)
            root.cleared();
    }

    Component.onCompleted: sync()
    onStateChanged: {
        if (state !== "level")
            nudgeOwed = -1;
    }

    Connections {
        target: root.shell

        function onNoticesChanged() {
            root.sync();
        }

        function onLevelBoundaryReached(direction) {
            // Quick access nudges its own row.
            if (!root.shell.indicatorShown)
                return;
            if (indicator.opacity < 1)
                root.nudgeOwed = direction;
            else
                nudge.play(direction);
        }
    }

    states: State {
        name: "level"
        when: root.shell.indicatorShown

        PropertyChanges {
            indicator.opacity: 1
            list.opacity: 0
        }
    }
    transitions: [
        Transition {
            to: "level"

            SequentialAnimation {
                NumberAnimation {
                    property: "opacity"
                    duration: Tokens.durationFast
                    easing.type: Tokens.easingEnter
                }
                ScriptAction {
                    script: {
                        if (root.nudgeOwed >= 0)
                            nudge.play(root.nudgeOwed);
                        root.nudgeOwed = -1;
                    }
                }
            }
        },
        Transition {
            from: "level"

            SequentialAnimation {
                ParallelAnimation {
                    NumberAnimation {
                        target: indicator
                        property: "opacity"
                        duration: Tokens.durationBase
                        easing.type: Tokens.easingExit
                    }
                    NumberAnimation {
                        target: list
                        property: "opacity"
                        duration: Tokens.durationBase
                        easing.type: Tokens.easingEnter
                    }
                }
                ScriptAction {
                    script: root.clearIfEmpty()
                }
            }
        }
    ]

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

        // The notices on screen, those fading out included: the view destroys
        // the delegate of a removed notice once its transition has ended.
        property int slots: 0

        // Left of quick access while it is open.
        readonly property real rightEdge: root.width - (root.shell.screen === Shell.QuickAccess ? metrics.overlayPanelWidth + metrics.space4 : metrics.marginX)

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

        remove: Transition {
            NumberAnimation {
                property: "opacity"
                to: 0
                // Under the level indicator it goes unseen.
                duration: root.state === "level" ? 0 : Tokens.durationBase
                easing.type: Tokens.easingExit
            }
        }
        displaced: Transition {
            NumberAnimation {
                property: "y"
                duration: Motion.reduced ? 0 : Tokens.durationBase
                easing.type: Tokens.easingMove
            }
        }

        delegate: Item {
            id: slot

            required property int kind
            required property int tone
            required property string name
            required property int count
            required property int others

            readonly property string iconName: {
                switch (kind) {
                case Shell.Updated:
                    return "check";
                case Shell.NowOnThisScreen:
                case Shell.NowOnExternalScreen:
                case Shell.NowOnDisplay:
                case Shell.SwitchFailed:
                    return "monitor";
                case Shell.SoundOnSpeakers:
                case Shell.SoundOnHeadphones:
                case Shell.SoundOnTv:
                case Shell.SoundOnDevice:
                    return "speaker-high";
                case Shell.GameBeyondConsole:
                case Shell.ControllerDisconnected:
                    return "game-controller";
                case Shell.NetworkNeedsAccount:
                case Shell.NetworkTooOld:
                case Shell.WifiBlocked:
                    return "wifi-high";
                case Shell.NotSavedStorageFull:
                case Shell.StorageAlmostFull:
                case Shell.StorageFilled:
                case Shell.DriveRemovedInGame:
                case Shell.ConnectDrive:
                case Shell.DriveReady:
                case Shell.DriveNotPrepared:
                case Shell.DriveEjected:
                case Shell.DriveNotEjected:
                case Shell.DriveNotForgotten:
                case Shell.GamesDriveUnreadable:
                case Shell.WaitForDrive:
                    return "hard-drive";
                case Shell.GamesToImport:
                case Shell.ProgramFound:
                case Shell.ProgramsToInstall:
                case Shell.RecipeBusy:
                case Shell.RecipeUnreadable:
                case Shell.RecipeLacksDownload:
                case Shell.RecipeLacksFile:
                case Shell.RecipeUnderWay:
                case Shell.RecipeInstalled:
                case Shell.RecipeOtherKind:
                case Shell.RecipeOpen:
                case Shell.RecipeNoRoom:
                case Shell.NothingToSupply:
                case Shell.BeingInstalled:
                case Shell.NoGamesFound:
                case Shell.DriveRemoved:
                case Shell.RemovedDuringImport:
                case Shell.ImportFinished:
                case Shell.TransferAdded:
                case Shell.NotEnoughSpace:
                case Shell.NothingSelected:
                case Shell.WaitForImport:
                case Shell.WaitForUpdate:
                case Shell.WaitForInstallation:
                case Shell.UpdateFound:
                case Shell.UpdateOnline:
                case Shell.UpdateReady:
                    return "download-simple";
                case Shell.ConnectToUpdate:
                case Shell.ConnectToInstall:
                case Shell.BatteryLow:
                case Shell.BatteryAlmostEmpty:
                    return "battery-low";
                case Shell.Charging:
                    return "battery-charging";
                case Shell.Charged:
                    return "battery-full";
                default:
                    return tone === Shell.WarningTone ? "warning" : "warning-circle";
                }
            }

            readonly property real natural: Math.min(metrics.noticeMaxWidth, list.rightEdge - metrics.marginX, sentence.implicitWidth + icon.width + row.spacing + 2 * metrics.space4)

            width: list.width
            height: notice.height

            Component.onCompleted: ++list.slots
            Component.onDestruction: {
                --list.slots;
                root.clearIfEmpty();
            }

            Rectangle {
                id: notice

                // The list places the slot; the notice drops inside it.
                SpringAnimation on y {
                    running: !Motion.reduced
                    from: -metrics.noticeDrop
                    to: 0
                    spring: Tokens.liftSpring
                    damping: Tokens.liftDamping
                    epsilon: metrics.travelEpsilon
                }
                NumberAnimation on opacity {
                    from: 0
                    to: 1
                    duration: Tokens.durationBase
                    easing.type: Tokens.easingEnter
                }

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

                        ToneIcon {
                            visible: !player.visible
                            size: metrics.iconSize
                            name: slot.iconName
                            tone: slot.tone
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
                        text: Strings.notice(slot.kind, slot.name, slot.app, slot.count, slot.others)
                    }
                }
            }
        }
    }

    LevelIndicator {
        id: indicator

        readonly property bool ofVolume: root.shell.indicatorLevel === Shell.VolumeLevel

        x: root.width - metrics.marginX - width
        y: metrics.marginTop
        opacity: 0
        metrics: metrics
        level: root.shell.indicatorPercent
        muted: root.shell.indicatorMuted
        icon: {
            if (!ofVolume)
                return "sun";
            return muted || level <= 0 ? "speaker-x" : "speaker-high";
        }
        transform: Nudge {
            id: nudge

            metrics: metrics
        }
    }
}
