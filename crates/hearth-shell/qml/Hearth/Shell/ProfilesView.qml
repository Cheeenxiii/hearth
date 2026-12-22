pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Profiles: the row of profiles, the page of one of them, or the pictures to
// choose from.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the focused element is drawn focused.
    required property bool showsFocus
    // Whether the screen has the focus, and its edges answer.
    property bool active: false

    // Text entry starts with it for a player who chose none.
    readonly property string defaultName: Strings.defaultName
    readonly property bool inPictures: shell.profilesPlace === Shell.AtProfilePicture || shell.profilesPlace === Shell.AtNewProfile
    readonly property string title: {
        if (shell.profilesPlace === Shell.AtProfilePage) {
            //: The page of one player of the console.
            return qsTr("Profile");
        }
        if (inPictures) {
            //: The title of the pictures that can stand for a player.
            return qsTr("Choose a picture");
        }
        //: The players of the console.
        return qsTr("Profiles");
    }
    readonly property var hints: {
        const back = {
            button: HintBar.Back,
            label: qsTr("Back")
        };
        const choose = {
            button: HintBar.Accept,
            label: qsTr("Choose")
        };
        if (shell.profilesPlace !== Shell.AtProfiles)
            return [back, choose];
        if (shell.profileFocus === shell.profiles.length)
            return [back,
                {
                    button: HintBar.Accept,
                    label: qsTr("Open")
                }
            ];
        return [back,
            {
                button: HintBar.Action,
                //: What a button does: opens the page of a profile, to change it.
                label: qsTr("Edit")
            },
            choose];
    }

    onDefaultNameChanged: shell.setDefaultName(defaultName)
    Component.onCompleted: shell.setDefaultName(defaultName)

    transform: Nudge {
        id: nudge

        metrics: root.metrics
    }

    ProfileTiles {
        id: tiles

        x: Math.round(overflows ? root.metrics.marginX : (root.width - width) / 2)
        y: Math.round((root.metrics.contentTop + root.metrics.contentBottom - fullHeight) / 2)
        shell: root.shell
        metrics: root.metrics
        available: root.width - 2 * root.metrics.marginX
        focusIndex: root.shell.profileFocus
        markedIndex: root.shell.currentProfile
        showsFocus: root.showsFocus
        addTile: root.shell.addProfileTile
        spinnerIndex: root.shell.profileSpinner
        opacity: root.shell.profilesPlace === Shell.AtProfiles ? 1 : 0
        visible: opacity > 0

        CrossFade on opacity {}
    }

    ProfilePage {
        anchors.fill: parent
        shell: root.shell
        metrics: root.metrics
        showsFocus: root.showsFocus
        opacity: root.shell.profilesPlace === Shell.AtProfilePage ? 1 : 0
        visible: opacity > 0

        CrossFade on opacity {}
    }

    AvatarGrid {
        anchors.fill: parent
        shell: root.shell
        metrics: root.metrics
        showsFocus: root.showsFocus
        opacity: root.inPictures ? 1 : 0
        visible: opacity > 0

        CrossFade on opacity {}
    }

    component CrossFade: Behavior {
        NumberAnimation {
            duration: Tokens.durationSlow
            easing.type: Tokens.easingMove
        }
    }

    Connections {
        target: root.shell
        enabled: root.active

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
