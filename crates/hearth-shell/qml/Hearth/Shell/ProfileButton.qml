import QtQuick
import Hearth.Design
import Hearth.Shell

// Home's way into Profiles: the current profile's avatar, with its name
// beside it while it is focused.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the button, when it has the focus, is drawn focused.
    required property bool showsFocus
    // Whether home has the focus, and its edges answer.
    property bool active: false
    readonly property bool focused: shell.systemFocus === Shell.ProfileButton
    readonly property var profile: shell.profiles[shell.currentProfile]

    implicitWidth: metrics.profileButton
    implicitHeight: metrics.profileButton
    transform: Nudge {
        id: nudge

        metrics: root.metrics
    }

    Tap {
        id: tap

        metrics: root.metrics
        enabled: root.active
        onTapped: point => root.shell.touchTapped(point.id, Shell.HomeButtons, 0)
    }

    Avatar {
        id: disc

        width: parent.width
        metrics: root.metrics
        picture: root.shell.avatarSource(root.profile.avatar)
        focused: root.focused && root.showsFocus
        transform: Lift {
            target: disc
            focused: disc.focused
            touched: tap.pressed
            focusScale: Tokens.buttonFocusScale
        }
    }

    UiText {
        anchors.left: disc.right
        anchors.leftMargin: root.metrics.focusGap + root.metrics.focusRingWidth + root.metrics.space3
        anchors.verticalCenter: disc.verticalCenter
        metrics: root.metrics
        textStyle: UiText.Label
        text: Strings.profileName(root.profile)
        opacity: disc.focused ? 1 : 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationFast
            }
        }
    }

    Connections {
        target: root.shell
        enabled: root.active && root.focused

        function onBoundaryReached(direction) {
            nudge.play(direction);
        }
    }
}
