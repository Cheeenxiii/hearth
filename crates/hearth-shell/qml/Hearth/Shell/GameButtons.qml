pragma ComponentBehavior: Bound

import QtQuick
import Hearth.Design
import Hearth.Shell

// What the buttons of the controller do in one game: a layout, then the
// controller with each button beside it, and what it does.
Item {
    id: root

    required property ShellController shell
    required property Metrics metrics
    // Whether the page has the focus, and its edges answer.
    required property bool active
    readonly property var buttons: shell.controllerButtons
    readonly property bool onLayout: shell.buttonsFocus < 0
    readonly property var focusedButton: buttons[shell.buttonsFocus] ?? null
    readonly property var drawing: shell.controllerDrawing
    // Left and right are the two sides of the drawing.
    readonly property var leftButtons: buttons.filter(button => button.left)
    readonly property var rightButtons: buttons.filter(button => !button.left)
    // The rows of the longer side and its two gaps end at `contentBottom` at
    // the latest.
    readonly property real calloutStep: Math.min(metrics.calloutHeight + metrics.space1, (metrics.contentBottom - calloutsTop - 2 * metrics.space4) / rightButtons.length)
    readonly property real calloutHeight: calloutStep - metrics.space1
    readonly property real calloutWidth: Math.min(metrics.calloutWidth, (width - 2 * metrics.marginX) * 0.28)
    readonly property real calloutsTop: metrics.contentTop + layoutRow.height + metrics.space4
    readonly property real calloutsLeft: width - metrics.marginX - calloutWidth
    // The left stick is above the D-pad on some controllers, under it on
    // others; their callouts follow, so that no two lines cross.
    readonly property bool stickFirst: lineEnd(Controller.L3Button).y < drawing.directionsY
    readonly property var hints: [
        ...(shell.gameLayout === Shell.ConsoleLayout ? [] : [
                {
                    button: HintBar.Action,
                    //: What a button does: the buttons of the game are again as Settings has them.
                    label: qsTr("Reset")
                }
            ]),
        {
            button: HintBar.Back,
            label: qsTr("Back")
        },
        onLayout ? {
            button: HintBar.LeftRight,
            //: What left and right do on a setting: they go through its choices.
            label: qsTr("Adjust")
        } : {
            button: HintBar.Accept,
            label: qsTr("Choose")
        }
    ]

    function layoutName(layout) {
        switch (layout) {
        case Shell.OriginalGameLayout:
            return Strings.buttonLayout(Shell.OriginalLayout);
        case Shell.MatchingGameLayout:
            return Strings.buttonLayout(Shell.MatchingLabels);
        case Shell.CustomGameLayout:
            //: The layout of the buttons of a game: the player's own.
            return qsTr("Custom");
        default:
            //: The layout of the buttons of a game: the one chosen in Settings.
            return qsTr("Same as Settings");
        }
    }

    function layoutDescription(layout) {
        switch (layout) {
        case Shell.OriginalGameLayout:
            return qsTr("Each button is where the game's own controller had it.");
        case Shell.MatchingGameLayout:
            return qsTr("A is on the button marked A, when your controller has one.");
        case Shell.CustomGameLayout:
            return qsTr("The buttons you chose for this game.");
        default:
            //: "Buttons in games" is the name of a setting.
            return qsTr("The choice of Buttons in games, in Settings.");
        }
    }

    function isFace(button) {
        return [Controller.TopButton, Controller.LeftButton, Controller.RightButton, Controller.BottomButton].includes(button);
    }

    // The top of the callout `index` rows down, after `gaps` groups.
    function calloutTop(index, gaps) {
        return calloutsTop + index * calloutStep + gaps * metrics.space4;
    }

    function leftTop(index) {
        const last = leftButtons.length - 1;
        return index < last ? calloutTop(index, 0) : calloutTop(stickFirst ? last : last + 1, 1);
    }

    function rightTop(index) {
        const faces = rightButtons.findIndex(button => isFace(button.place));
        return calloutTop(index, index < faces ? 0 : index < faces + 4 ? 1 : 2);
    }

    // Where the line of a button ends on the drawing, in its units.
    function lineEnd(button) {
        return drawing.lines.find(line => line.button === button) ?? {
            x: drawing.faceLineX,
            y: drawing.faceLineY
        };
    }

    transform: Nudge {
        id: nudge

        metrics: root.metrics
    }

    MenuRow {
        id: layoutRow

        anchors.horizontalCenter: parent.horizontalCenter
        y: root.metrics.contentTop
        width: Math.min(root.metrics.dialogWidth, root.width - 2 * root.metrics.marginX)
        color: focused ? Tokens.bgElevated : Tokens.bgRaised
        metrics: root.metrics
        text: qsTr("Button layout")
        value: root.layoutName(root.shell.gameLayout)
        focused: root.onLayout && root.active
    }

    ControllerDrawing {
        id: controller

        readonly property real room: root.calloutsLeft - root.metrics.marginX - root.calloutWidth - 2 * root.metrics.calloutGap
        readonly property real maxHeight: description.y - root.metrics.space3 - y

        function pointX(x) {
            return controller.x + (x - drawing.left) * factor;
        }

        function pointY(y) {
            return controller.y + (y - drawing.top) * factor;
        }

        anchors.horizontalCenter: parent.horizontalCenter
        // The lines of the first callouts pass above it.
        y: root.calloutsTop + root.calloutHeight / 2 + root.metrics.space4
        width: Math.min(room, maxHeight * drawing.width / drawing.height)
        drawing: root.drawing
        litButton: root.focusedButton?.place ?? -1
        showsSigns: root.shell.buttonLabels !== Controller.Position
    }

    // The face buttons share a line, which ends on the circle around them.
    Rectangle {
        readonly property bool lit: root.isFace(root.focusedButton?.place)

        x: controller.pointX(root.drawing.faceX) - width / 2
        y: controller.pointY(root.drawing.faceY) - height / 2
        width: 2 * root.drawing.faceRadius * controller.factor
        height: width
        radius: width / 2
        color: "transparent"
        border.color: lit ? Tokens.focusRing : Tokens.textDisabled
        border.width: lit ? root.metrics.calloutLineLit : root.metrics.calloutLine
    }

    component Line: CalloutLine {
        // Where the line ends on the drawing.
        required property var end
        required property bool onLeft

        anchors.fill: parent
        metrics: root.metrics
        fromX: onLeft ? root.metrics.marginX + root.calloutWidth : root.calloutsLeft
        turnX: fromX + (onLeft ? 1 : -1) * root.metrics.calloutGap / 2
        toX: controller.pointX(end.x)
        toY: controller.pointY(end.y)
    }

    Line {
        id: directionsLine

        lit: false
        onLeft: true
        fromY: directions.y + directions.height / 2
        end: ({
                x: root.drawing.directionsX,
                y: root.drawing.directionsY
            })
    }

    // The directions of the game stay where they are.
    ButtonCallout {
        id: directions

        x: root.metrics.marginX
        y: root.calloutTop(root.leftButtons.length - (root.stickFirst ? 0 : 1), 1)
        width: root.calloutWidth
        height: root.calloutHeight
        metrics: root.metrics
        color: "transparent"
        tint: Tokens.textTertiary
        onLeft: true
        //: What the D-pad does in a game.
        text: qsTr("Directions")

        ButtonGlyph {
            name: "xbox_dpad"
            size: root.metrics.glyphSize
            color: Tokens.textTertiary
        }
    }

    Repeater {
        model: root.buttons

        delegate: Item {
            id: button

            required property int index
            required property var modelData
            readonly property int place: modelData.place
            readonly property bool onLeft: modelData.left
            readonly property bool isFocused: index === root.shell.buttonsFocus
            readonly property int row: onLeft ? index : index - root.leftButtons.length

            anchors.fill: parent
            z: isFocused ? 1 : 0

            Line {
                // The first of the face buttons has the line of all four.
                visible: button.place === Controller.TopButton || !root.isFace(button.place)
                lit: button.isFocused || button.place === Controller.TopButton && root.isFace(root.focusedButton?.place)
                onLeft: button.onLeft
                fromY: callout.y + callout.height / 2
                end: root.lineEnd(button.place)

                // The lines of the two in the middle come from above.
                Binding on turnX {
                    when: button.place === Controller.SelectButton || button.place === Controller.StartButton
                    value: controller.pointX(button.onLeft ? root.drawing.leftTurn : root.drawing.rightTurn)
                }
            }

            ButtonCallout {
                id: callout

                x: button.onLeft ? root.metrics.marginX : root.calloutsLeft
                y: button.onLeft ? root.leftTop(button.row) : root.rightTop(button.row)
                width: root.calloutWidth
                height: root.calloutHeight
                metrics: root.metrics
                onLeft: button.onLeft
                focused: button.isFocused && root.active
                tint: button.modelData.mark < 0 && !focused ? Tokens.textTertiary : Tokens.textPrimary
                text: button.modelData.mark < 0 ? "\u2013" : Strings.gameButton(button.modelData.mark)

                ControllerGlyph {
                    place: button.place
                    buttonLabels: root.shell.buttonLabels
                    size: root.metrics.glyphSize
                    color: callout.focused ? callout.tint : Tokens.textSecondary
                }
            }
        }
    }

    // Two lines high, whatever it says, so that the focus moves nothing.
    Item {
        id: description

        x: root.metrics.marginX
        y: root.height - root.metrics.descriptionBottom - height
        // The line of the lowest button crosses the right half.
        width: Math.min(root.metrics.readingWidth, root.width / 2 - x)
        height: 2 * root.metrics.bodyLine

        UiText {
            visible: root.onLayout
            anchors.bottom: parent.bottom
            width: parent.width
            metrics: root.metrics
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
            text: root.layoutDescription(root.shell.gameLayout)
        }

        ControllerGlyph {
            id: focusedGlyph

            visible: !root.onLayout
            anchors.left: parent.left
            anchors.verticalCenter: focusedText.verticalCenter
            place: root.focusedButton?.place ?? -1
            buttonLabels: root.shell.buttonLabels
            size: root.metrics.glyphSize
            color: Tokens.textSecondary
        }

        UiText {
            id: focusedText

            visible: !root.onLayout
            anchors.left: focusedGlyph.right
            anchors.leftMargin: root.metrics.hintGlyphGap
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            metrics: root.metrics
            color: Tokens.textSecondary
            wrapMode: Text.Wrap
            text: {
                const mark = root.focusedButton?.mark ?? -1;
                if (mark < 0)
                    //: After the drawing of a button of the player's controller.
                    return qsTr("on your controller does nothing in this game.");
                //: After the drawing of a button of the player's controller. %1 is a button of the game's own console, such as "A" or "Start".
                return qsTr("on your controller is %1 in this game.").arg(Strings.gameButton(mark));
            }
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
