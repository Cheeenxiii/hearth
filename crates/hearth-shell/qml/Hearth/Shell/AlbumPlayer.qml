import QtQuick
import Hearth.Design
import Hearth.Shell

// A picture of the album on the whole screen, in its own shape.
PlayerTemplate {
    id: root

    readonly property int picture: shell.albumFocus
    // What the album says of a picture may change with its contents.
    readonly property int revision: shell.albumRevision

    title: {
        void revision;
        return shell.pictureOpen ? shell.albumTitle(picture) : "";
    }
    detail: {
        void revision;
        return shell.pictureOpen ? Strings.moment(shell.albumMoment(picture)) : "";
    }
    showsControls: shell.pictureControls
    hints: [
        {
            button: HintBar.Menu,
            label: qsTr("Options")
        },
        {
            button: HintBar.Back,
            label: qsTr("Back")
        },
        {
            button: HintBar.Accept,
            //: What a button does: the name of the picture and the buttons leave the screen.
            label: qsTr("Hide")
        }
    ]

    Image {
        id: image

        anchors.fill: parent
        source: {
            void root.revision;
            return root.shell.pictureOpen ? root.shell.albumPicture(root.picture) : "";
        }
        sourceSize: Qt.size(Math.ceil(width * Screen.devicePixelRatio), Math.ceil(height * Screen.devicePixelRatio))
        asynchronous: true
        retainWhileLoading: true
        cache: false
        fillMode: Image.PreserveAspectFit
    }

    UiText {
        visible: image.status === Image.Error
        x: root.metrics.marginX
        anchors.verticalCenter: parent.verticalCenter
        metrics: root.metrics
        color: Tokens.textSecondary
        text: qsTr("This picture can't be opened")
    }
}
