# Design

How Hearth looks, sounds and responds. The shell (`hearth-shell`) implements this; the Rust state machine owns every state named here, and QML only renders and animates it ([ADR 0010](../adr/0010-ui-toolkit-by-prototype.md)).

| Document | Content |
|---|---|
| [experience.md](experience.md) | Principles, screens, user journeys, every visible state and transition |
| [interaction.md](interaction.md) | Controller actions, focus model, navigation repeat, Back and HOME on each screen |
| [design-system.md](design-system.md) | Colour, type, spacing, components, motion, sound, accessibility; the names of the `Hearth.Design` QML tokens (M1) |
| [templates.md](templates.md) | The seven screen templates and three layers every screen is built from |
| [assets.md](assets.md) | Third-party typeface, icons, button glyphs and sounds, with sources and licences |
| [multi-screen.md](multi-screen.md) | Secondary outputs, two-screen games, layouts |
| [inventory.md](inventory.md) | Every visible and audible moment, with its template and the document that specifies it |
| [lifecycle.md](lifecycle.md) | Boot, first boot, sleep, idle, power menu, update, factory reset, installation, failure screens |
| [feedback.md](feedback.md) | Notices, volume and brightness, battery, controllers, Bluetooth, displays, USB drives, storage |
| [content.md](content.md) | Game options, sort and filter, game details, import, removal, Settings pages, About |
| [technical-needs.md](technical-needs.md) | What the shell needs from the compositor, the game host, the system image and services, and the library, with the current state of each |
| [review-checklist.md](review-checklist.md) | The review list every design change is checked against |

Mockups are rendered at 1280x800, 1920x1080 and on two outputs (1920x1080 above 1240x1080). They are kept outside the repository; the values in these documents and in `Hearth.Design` are the reference, and a mockup that disagrees with them is wrong.

## Open questions

Each needs a decision outside the shell before the feature it blocks:

1. **Button glyphs.** Hints show Kenney Input Prompts glyphs for the active controller's family ([interaction.md](interaction.md#button-glyphs)). The shell does not know the family: InputPlumber does, and only the compositor talks to it ([ADR 0011](../adr/0011-input-focus-in-the-compositor.md)). Needed by M1 for the right glyph set; until then the generic set of Kenney Input Prompts is used.
2. **Two-screen layout choice** (M4). [`hearth-game-v1`](../../protocols/wayland/hearth-game-v1.xml) fixes side by side on a single output. The layouts in [multi-screen.md](multi-screen.md#one-output) need a request through which the shell asks the compositor for a layout.
3. **Game picture settings** (M1 polish). The blurred fill of the bars around a game picture ("Blurred picture"), sharpness and "Fill the screen" ([experience.md](experience.md#the-game-picture)) are drawn by `hearth-emu` inside its own frame. They need a way for the shell to pass these settings to the game host: [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) or the engine manifest. The "Blurred picture" fill also moves a blur into the game host, while [ADR 0010](../adr/0010-ui-toolkit-by-prototype.md) places blur in the compositor for the overlay; the decision must be recorded in an ADR.
4. **Primary output choice** (M4). The primary output is the first connected one. A device whose two panels are enumerated in the wrong order needs a user-visible choice, carried by `hearth-shell-v1`.
5. **Idle blanking of secondary outputs** (M4). The shell receives no input during play, so it cannot tell when the player has been idle; the compositor, which sees all input, would need to report idleness (for example through `ext-idle-notify-v1`, unverified).
6. **Quick button and keyboard HOME during a game** (M1). Only controller `guide` reaches the shell while a game has focus; routing the device's quick button is unverified ([ADR 0011](../adr/0011-input-focus-in-the-compositor.md)), and the keyboard's Super key goes to the game. Until settled, HOME held opens quick settings and keyboards cannot open the overlay.
7. **Atomic saves** (M1). The crash notice promises the last save is intact; that needs `hearth-emu` to write saves atomically (write, then rename), which no interface states yet.
8. **Boot splash before the compositor.** The requirement is no black frame and no flicker between the firmware logo and the shell's first frame, and the boot screen shows only the Wordmark ([lifecycle.md](lifecycle.md#boot)). Which component draws it before the compositor runs needs an ADR.
9. **Text drawn without the shell.** The boot screen's wordmark ([lifecycle.md](lifecycle.md#boot)) and, when the shell cannot start, a sentence in the interface language with button hints ([lifecycle.md](lifecycle.md#unrecoverable-failure)) must show while no shell runs. The compositor parses no fonts ([ADR 0006](../adr/0006-in-house-smithay-compositor.md)), so either it gains one or a minimal recovery client is added: an architecture decision.
