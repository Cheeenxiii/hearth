import Hearth.Design

// A Phosphor icon by name.
PathShape {
    required property string name

    path: Icons.path(name)
    drawingSize: Icons.viewBoxSize
}
