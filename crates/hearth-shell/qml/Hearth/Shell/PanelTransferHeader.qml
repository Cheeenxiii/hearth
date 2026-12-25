import Hearth.Design
import Hearth.Shell

// The transfer a panel is about: its cover, its title and caption lines.
PanelHeader {
    id: root

    // As `ShellController.transfers` has it, or empty.
    required property var transfer

    name: transfer.title ?? ""

    GameTile {
        width: root.metrics.panelArt
        height: width
        metrics: root.metrics
        name: ""
        cover: root.transfer.cover ?? ""
        showsTitle: false
    }
}
