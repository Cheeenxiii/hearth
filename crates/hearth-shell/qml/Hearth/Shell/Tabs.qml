pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// The tabs of a screen, between the glyphs of the buttons that change them.
// Tabs that do not all fit scroll between the glyphs, the active one in the
// middle.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property list<string> labels
    // The position of the active tab.
    required property int current

    readonly property Item activeTab: tabs.count > 0 ? tabs.itemAt(current) : null
    readonly property real overflow: Math.max(0, row.width - viewport.width)
    readonly property real ends: metrics.glyphSize + metrics.space3
    property real scroll: activeTab ? Math.max(0, Math.min(activeTab.x + (activeTab.width - viewport.width) / 2, overflow)) : 0

    // As printed; on an unknown controller, by the names of their positions.
    function glyph(left) {
        switch (shell.buttonLabels) {
        case Shell.Xbox:
            return left ? "xbox_lb" : "xbox_rb";
        case Shell.PlayStation:
            return left ? "playstation_trigger_l1_alternative" : "playstation_trigger_r1_alternative";
        case Shell.Nintendo:
            return left ? "switch_button_l" : "switch_button_r";
        default:
            return left ? "steamdeck_button_l1" : "steamdeck_button_r1";
        }
    }

    implicitHeight: row.height

    Behavior on scroll {
        enabled: !root.shell.reducedMotion

        SpringAnimation {
            spring: Tokens.scrollSpring
            damping: Tokens.scrollDamping
        }
    }

    ButtonGlyph {
        anchors.verticalCenter: parent.verticalCenter
        name: root.glyph(true)
        size: root.metrics.glyphSize
        color: Tokens.textPrimary
    }

    Item {
        id: viewport

        x: root.ends
        width: Math.min(row.width, root.width - 2 * root.ends)
        height: parent.height
        clip: root.overflow > 0

        Row {
            id: row

            x: -root.scroll
            spacing: root.metrics.space2

            Repeater {
                id: tabs

                model: root.labels

                delegate: Rectangle {
                    id: tab

                    required property int index
                    required property string modelData
                    readonly property bool active: index === root.current

                    width: label.implicitWidth + 2 * root.metrics.tabPaddingX
                    height: label.implicitHeight + 2 * root.metrics.tabPaddingY
                    radius: height / 2
                    color: active ? Tokens.bgElevated : "transparent"

                    UiText {
                        id: label

                        anchors.centerIn: parent
                        metrics: root.metrics
                        textStyle: UiText.Label
                        color: tab.active ? Tokens.textPrimary : Tokens.textSecondary
                        text: tab.modelData
                    }
                }
            }
        }

        Fade {
            width: root.metrics.space6
            opacity: Math.min(1, root.scroll / width)
        }

        Fade {
            anchors.right: parent.right
            width: root.metrics.space6
            rotation: 180
            opacity: Math.min(1, (root.overflow - root.scroll) / width)
        }
    }

    ButtonGlyph {
        x: viewport.x + viewport.width + root.metrics.space3
        anchors.verticalCenter: parent.verticalCenter
        name: root.glyph(false)
        size: root.metrics.glyphSize
        color: Tokens.textPrimary
    }

    // From the background, at its left, to the tabs that scroll under it.
    component Fade: Rectangle {
        height: parent.height
        gradient: Gradient {
            orientation: Gradient.Horizontal

            GradientStop {
                position: 0
                color: Tokens.bgBase
            }
            GradientStop {
                position: 1
                color: Qt.alpha(Tokens.bgBase, 0)
            }
        }
    }
}
