pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What a button of the controller is to do in a game: the buttons of the
// game's own console, each with the button that does it now.
DialogTemplate {
    id: root

    // Kept while the dialog fades out.
    property int place: -1
    property int mark: -1
    property var choices: []
    property int choiceFocus: -1

    Binding on place {
        when: root.shown
        value: root.shell.controllerButtons[root.shell.buttonsFocus]?.place ?? -1
        restoreMode: Binding.RestoreNone
    }

    Binding on mark {
        when: root.shown
        value: root.shell.controllerButtons[root.shell.buttonsFocus]?.mark ?? -1
        restoreMode: Binding.RestoreNone
    }

    Binding on choices {
        when: root.shown
        value: root.shell.gameButtonChoices
        restoreMode: Binding.RestoreNone
    }

    Binding on choiceFocus {
        when: root.shown
        value: root.shell.buttonChoiceFocus
        restoreMode: Binding.RestoreNone
    }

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

        width: parent.width
        height: Math.min(list.contentHeight, Math.floor(room / root.metrics.rowHeight) * root.metrics.rowHeight)

        RowList {
            id: list

            anchors.fill: parent
            metrics: root.metrics
            shell: root.shell
            focusIndex: root.choiceFocus
            places: root.choices.map((choice, i) => ({
                        top: i * metrics.rowHeight,
                        stop: i * metrics.rowHeight
                    }))

            Repeater {
                model: root.choices

                delegate: RowFrame {
                    id: row

                    required property int index
                    required property var modelData
                    readonly property bool isCurrent: modelData.place === root.place

                    y: index * root.metrics.rowHeight
                    width: list.width
                    metrics: root.metrics
                    focused: index === root.choiceFocus && root.active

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
