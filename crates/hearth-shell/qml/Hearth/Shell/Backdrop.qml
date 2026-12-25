import QtQuick
import Hearth.Design
import Hearth.Shell

// The picture of a theme, which lets the background of the screens through so
// that what is over it can be read. Nothing for a theme without a picture.
Image {
    required property ShellController shell
    // By its place in `ShellController.themes`.
    required property int theme
    // Whether it is on its way.
    readonly property bool loading: status === Image.Loading

    source: height > 0 ? shell.themeSource(theme) : ""
    opacity: shell.themeOpacity(theme)
    // Read at the size it shows, and never larger than its file.
    sourceSize.height: Math.min(Tokens.themeHeight, Math.max(height, width * 9 / 16) * Screen.devicePixelRatio)
    retainWhileLoading: true
    fillMode: Image.PreserveAspectCrop
    asynchronous: true
}
