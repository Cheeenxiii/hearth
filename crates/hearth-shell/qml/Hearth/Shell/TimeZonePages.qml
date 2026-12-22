import QtQuick
import Hearth.Design
import Hearth.Shell

// The lists a time zone is chosen from: the regions, then over them the
// cities of one.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    required property bool showsFocus

    component Page: ChoicePage {
        required property bool open

        anchors.fill: parent
        shell: root.shell
        metrics: root.metrics
        showsFocus: root.showsFocus
        opacity: open ? 1 : 0
        visible: opacity > 0

        Behavior on opacity {
            NumberAnimation {
                duration: Tokens.durationSlow
                easing.type: Tokens.easingMove
            }
        }
    }

    Page {
        open: root.shell.zoneRegion >= 0 && root.shell.zoneCity < 0
        title: qsTr("Time zone")
        rows: root.shell.zoneRegions.map(region => ({
                    text: Strings.zoneRegion(region)
                }))
        focusIndex: root.shell.zoneRegion
    }

    Page {
        // Kept while the page fades out.
        property int region

        Binding on region {
            when: root.shell.zoneRegion >= 0
            value: root.shell.zoneRegions[root.shell.zoneRegion] ?? -1
            restoreMode: Binding.RestoreNone
        }

        open: root.shell.zoneCity >= 0
        title: Strings.zoneRegion(region)
        rows: root.shell.zoneCities.map((city, i) => ({
                    text: city.name,
                    value: Strings.offset(city.offset),
                    checked: i === root.shell.zoneCurrentCity
                }))
        focusIndex: root.shell.zoneCity
    }
}
