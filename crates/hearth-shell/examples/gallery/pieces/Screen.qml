import QtQuick
import Hearth.Design
import Hearth.Shell

// The frame of T2, T3 and T10: the title, the hints, and the tabs if there are any.
Item {
    id: root

    required property Metrics metrics
    required property ShellController shell
    property string title
    // What is told beside the title, such as how many there are.
    property string aside
    property list<string> tabs
    property int tab: 0
    property var hints: []
    default property alias content: page.data

    Item {
        id: page

        anchors.fill: parent
    }

    // What scrolls ends above the hints.
    Rectangle {
        y: root.metrics.contentBottom - root.metrics.hintFade
        width: parent.width
        height: root.metrics.hintFade
        gradient: Gradient {
            GradientStop {
                position: 0
                color: Qt.alpha(Tokens.bgBase, 0)
            }
            GradientStop {
                position: 1
                color: Tokens.bgBase
            }
        }
    }

    Rectangle {
        y: root.metrics.contentBottom
        width: parent.width
        height: parent.height - y
        color: Tokens.bgBase
    }

    StatusBar {
        metrics: root.metrics
        shell: root.shell

        UiText {
            id: name

            metrics: root.metrics
            textStyle: UiText.Title
            text: root.title
        }

        UiText {
            anchors.baseline: name.baseline
            metrics: root.metrics
            textStyle: UiText.Label
            color: Tokens.textTertiary
            text: root.aside
        }
    }

    Tabs {
        x: root.metrics.marginX
        y: root.metrics.tabBarTop
        width: parent.width - 2 * x
        visible: root.tabs.length > 0
        shell: root.shell
        metrics: root.metrics
        labels: root.tabs
        current: root.tab
    }

    HintBar {
        anchors.right: parent.right
        anchors.rightMargin: root.metrics.marginX
        metrics: root.metrics
        buttonLabels: root.shell.buttonLabels
        confirmsRight: root.shell.confirmsRight
        hints: root.hints
    }
}
