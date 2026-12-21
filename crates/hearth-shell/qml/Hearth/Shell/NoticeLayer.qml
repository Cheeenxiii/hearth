pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// Notices, top centre of the primary output, newest on top. The window
// never takes focus and shows only while there are notices.
Item {
    id: root

    required property ShellController shell

    Metrics {
        id: metrics

        viewHeight: root.height
        // The "Interface size" setting, Standard until settings exist.
        uiScale: 1
    }

    Column {
        anchors.horizontalCenter: parent.horizontalCenter
        y: metrics.marginTop
        spacing: metrics.space2

        Repeater {
            model: root.shell.notices

            delegate: Rectangle {
                id: notice

                required property var modelData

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

                    // Every notice so far reports a failure.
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
                        text: Strings.notice(notice.modelData.kind, root.shell.titleName(notice.modelData.game))
                    }
                }
            }
        }
    }
}
