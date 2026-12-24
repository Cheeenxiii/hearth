import Hearth.Shell

// The game a panel is about: its art, its title and caption lines.
PanelHeader {
    id: root

    required property ShellController shell
    // Negative for none.
    required property int game

    name: game >= 0 ? shell.titleName(game) : ""

    GamePicture {
        width: root.metrics.panelArt
        metrics: root.metrics
        shell: root.shell
        game: root.game
    }
}
