pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What a button of the controller is to do in a game: the buttons of the
// game's own console, each with the button that does it now.
DialogTemplate {
    id: root

    readonly property var button: shell.controllerButtons[shell.buttonsFocus]
    readonly property int place: button?.place ?? -1
    readonly property int mark: button?.mark ?? -1

    shown: shell.choosingButton
    cardWidth: metrics.choiceWidth
    hints: [
        {
            button: HintBar.Back,
            label: qsTr("Cancel")
        },
        {
            button: HintBar.Accept,
            label: qsTr("Choose")
        }
    ]

    Row {
        id: title

        spacing: root.metrics.space3

        ControllerGlyph {
            anchors.verticalCenter: parent.verticalCenter
            place: root.place
            buttonLabels: root.shell.buttonLabels
            size: root.metrics.glyphSize
            color: Tokens.textPrimary
        }

        UiText {
            anchors.verticalCenter: parent.verticalCenter
            metrics: root.metrics
            textStyle: UiText.Heading
            //: The title of a list of the buttons of a game's own console, after the drawing of a button of the player's controller.
            text: qsTr("acts in this game as")
        }
    }

    Item {
        readonly property real room: root.maxContentHeight - title.height - root.metrics.space5
        readonly property real rowHeight: list.items[0]?.height ?? root.metrics.rowHeight

        width: parent.width
        height: Math.min(list.contentHeight, Math.floor(room / rowHeight) * rowHeight)

        RowList {
            id: list

            anchors.fill: parent
            metrics: root.metrics
            focusIndex: root.shell.buttonChoiceFocus

            Repeater {
                model: root.shell.gameButtonChoices

                delegate: RowFrame {
                    id: row

                    required property int index
                    required property var modelData
                    readonly property bool isCurrent: modelData.place === root.place

                    y: list.places[index]?.top ?? 0
                    width: list.width
                    metrics: root.metrics
                    focused: index === root.shell.buttonChoiceFocus && root.active

                    UiText {
                        anchors.left: parent.left
                        anchors.leftMargin: row.contentX
                        anchors.verticalCenter: parent.verticalCenter
                        metrics: root.metrics
                        text: Strings.gameButton(row.modelData.mark)
                    }

                    Row {
                        anchors.right: parent.right
                        anchors.rightMargin: root.metrics.rowPadding
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: root.metrics.space3

                        UiText {
                            visible: row.isCurrent || row.focused
                            anchors.verticalCenter: parent.verticalCenter
                            metrics: root.metrics
                            textStyle: UiText.Caption
                            color: Tokens.textSecondary
                            text: {
                                if (row.isCurrent)
                                    //: Of the button of a list that is chosen now.
                                    return qsTr("Current");
                                //: Before the drawing of a button of the controller: choosing this one makes the two trade places.
                                return root.mark >= 0 ? qsTr("Trades with") :
                                //: Before the drawing of a button of the controller, which does this now and will do nothing.
                                qsTr("Taken from");
                            }
                        }

                        ControllerGlyph {
                            visible: !row.isCurrent
                            anchors.verticalCenter: parent.verticalCenter
                            place: row.modelData.place
                            buttonLabels: root.shell.buttonLabels
                            size: root.metrics.glyphSize
                            color: row.focused ? row.tint : Tokens.textSecondary
                        }
                    }
                }
            }
        }

        ScrollIndicator {
            anchors.left: parent.right
            anchors.leftMargin: root.metrics.space3
            height: parent.height
            metrics: root.metrics
            total: list.contentHeight
            shown: list.height
            from: list.scroll
        }
    }
}
