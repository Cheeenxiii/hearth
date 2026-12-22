# Design

How Hearth looks, sounds and responds. The shell (`hearth-shell`) implements this; the Rust state machine owns every state named here, and QML only renders and animates it ([ADR 0010](../adr/0010-ui-toolkit-by-prototype.md)).

| Document | Content |
|---|---|
| [experience.md](experience.md) | Principles (including the one place of each setting), screens, the quick menu, user journeys, every visible state and transition |
| [interaction.md](interaction.md) | Controller actions, button glyphs, navigation repeat |
| [navigation.md](navigation.md) | The navigation model: button grammar, stack, focus on entry, layers, Back and HOME and their exceptions |
| [navigation.toml](navigation.toml) | The navigation graph of every screen and layer, walked by the shell's tests |
| [design-system.md](design-system.md) | Colour, type, spacing, components, motion, sound, accessibility; the names of the `Hearth.Design` QML tokens (M1) |
| [templates.md](templates.md) | The eight screen templates and four layers every screen is built from |
| [assets.md](assets.md) | Third-party typeface, icons, button glyphs and sounds, with sources and licences |
| [keyboard.md](keyboard.md) | The on-screen keyboard: text entry, keys, controller, touch, sizes, latency |
| [multi-screen.md](multi-screen.md) | Display modes, hotplug, secondary outputs, two-screen games, layouts, the compositor contract |
| [inventory.md](inventory.md) | Every visible and audible moment, with its template and the document that specifies it |
| [lifecycle.md](lifecycle.md) | Boot, first boot, sleep, idle, power menu, update, factory reset, installation, failure screens |
| [feedback.md](feedback.md) | Notices, volume and brightness, battery, controllers, Bluetooth, network, displays, USB drives, storage |
| [content.md](content.md) | Game options, sort and filter, game details, import, removal, Settings pages, networks, About |
| [technical-needs.md](technical-needs.md) | What the shell needs from the compositor, the game host, the system image and services, and the library, with the current state of each |
| [review-checklist.md](review-checklist.md) | The review list every design change is checked against |

Mockups are rendered at 1280x800, 1920x1080 and on two outputs (1920x1080 above 1240x1080). They are kept outside the repository; the values in these documents and in `Hearth.Design` are the reference, and a mockup that disagrees with them is wrong.

## Open questions

Each needs a decision outside the shell before the feature it blocks:

1. **Button glyphs.** Hints show Kenney Input Prompts glyphs for the active controller's family ([interaction.md](interaction.md#button-glyphs)). Decided in [ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md): the compositor sends `hearth_shell_v1.button_labels` for the controller last used; position glyphs are used for `position` (unknown controllers).
2. **Two-screen layout choice** (M6). [`hearth-game-v1`](../../protocols/wayland/hearth-game-v1.xml) fixes side by side on a single output. The layouts in [multi-screen.md](multi-screen.md#one-output) need a request through which the shell asks the compositor for a layout.
3. **Game picture settings** (M1 polish). Decided in [ADR 0016](../adr/0016-game-host-draws-around-the-picture.md): `hearth-emu` draws the bars and the blurred fill inside its own frame; the shell passes the settings when it starts the game and, for an open game, through properties of [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml). The compositor draws no blur.
4. **Primary output choice** (M6). Decided in [ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md), amended by [ADR 0026](../adr/0026-display-switching-without-dialogs.md): the shell owns the setting and sends the enabled outputs and the primary together in `hearth_shell_v1.configure_outputs`.
5. **Idle blanking of secondary outputs** (M6). Decided in [ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md): the compositor provides `ext-idle-notify-v1`, counting controller input in every intercept mode; implemented in M6.
6. **Quick button and keyboard HOME during a game** (M1). Decided in [ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md): `quick` reaches the shell in every state, like `guide`, and opens the quick menu, as a hold of HOME does ([ADR 0038](../adr/0038-home-goes-home.md)). Still open: the keyboard's Super key, which the ADR sends as `guide`, and the quick button in pass mode, which depends on InputPlumber's intercept activation; both are unverified until the image runs the Steam Deck controller twin.
7. **Atomic saves** (M1). The crash notice promises the last save is intact. Decided in [ADR 0013](../adr/0013-game-saves.md): `hearth-emu` keeps two generations, each written, synced and renamed into place, durable within 5 s of the game writing it and before `Pause()` returns.
8. **Boot splash before the compositor.** Decided in [ADR 0014](../adr/0014-no-splash-before-the-compositor.md): nothing draws before the compositor or after it. The firmware's picture or a dark screen shows until the compositor's first frame, a flat `bgBase`; the wordmark arrives with the shell's boot scene.
9. **Text drawn without the shell.** Decided in [ADR 0015](../adr/0015-text-is-a-client-surface.md): the compositor draws no text. The shell's first frame is the boot scene, the compositor keeps the shell's last frame while none is bound, a separate recovery client shows the failure screens, and Plymouth shows one English sentence when no session can start. [lifecycle.md](lifecycle.md#unrecoverable-failure) and [technical-needs.md](technical-needs.md#failure-screen) follow that record.
10. **On-screen keyboard** (M5). Decided in [ADR 0035](../adr/0035-on-screen-keyboard.md) and designed in [keyboard.md](keyboard.md): the shell draws it, for touch and controller. No journey asks for text before it is built ([principle 7](experience.md#principles)). Still open: text in Windows programs that draw their own fields and read keys.
11. **Games through Proton and a change of output.** Whether a game that does not handle a resize shows a wrong picture, stays on the old size or must restart is unverified ([multi-screen.md](multi-screen.md#open-questions)).
12. **Machines that cannot drive two displays at once.** A change of display enables the new output before it disables the old one; whether any target machine refuses that is unverified ([multi-screen.md](multi-screen.md#open-questions)).
13. **Network stack** (M7). Decided in [ADR 0036](../adr/0036-networkmanager-for-an-optional-network.md): NetworkManager with wpa_supplicant, off until the player sets it up.
