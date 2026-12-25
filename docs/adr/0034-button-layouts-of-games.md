# 0034: Button layouts of games are InputPlumber profiles loaded while the game has focus

Status: accepted (2026-12-22), amended by [0041](0041-recipes.md) (named actions of native games, which can send several buttons), [0044](0044-confirm-follows-the-controller.md) (a layout for apps too), [0070](0070-one-home-of-paired-devices.md) (the layout made for a game is shared between consoles) and [0071](0071-the-controls-a-machine-has.md) (back buttons, and the controls a machine has)

## Context
A console's A is not where every controller has its A. The SNES and an Xbox controller both have A, B, X and Y, at exchanged places; a Mega Drive has A, B, C in a row and X, Y, Z above. Hearth keeps each button where the console's own controller had it, as the [engine manifests](../../protocols/engine-manifest.md) say. That is right for the hands and wrong for the eyes: "Press A" in the game is then the button marked B on an Xbox controller.

The project owner wants the choice, between the original layout and matching labels, for every game and for one game, beside the choice of each button for one game. The same choice should later serve PC games.

What each part knows:
- The labels of a controller are known per controller, in the compositor ([0012](0012-shell-protocol-input-and-outputs.md)); two players may hold different ones.
- The buttons of a console are known per system, in the engine manifest.
- The game host sees InputPlumber's virtual gamepads and not the controllers behind them ([0009](0009-inputplumber-and-standard-hardware-knowledge.md)), and a PC game runs without a game host.
- InputPlumber already turns every button of a physical controller into one of the virtual gamepad, and can load another device profile at any time: `LoadProfileFromYaml` on a composite device, read in its source at the pinned commit.

## Decision
**A layout is a device profile of InputPlumber.** While a game has focus, each controller has the profile that gives the game the buttons it is to see; the shell never sees the layout. The game, its engine and `org.hearth.Game1` know nothing of it, so one mechanism serves every game, and controllers with different labels each get their own.

- **The shell decides.** `hearth_shell_v1.set_game_buttons(labels, buttons)` says, for the controllers with these labels, which button games see for each of the twelve that can move: the face buttons, L, R, L2, R2, L3, R3, view and menu. The shell sends it for each family of labels when a game opens and when the setting changes.
- **The compositor applies**, as the only client of InputPlumber ([0011](0011-input-focus-in-the-compositor.md)). When a game takes the focus it loads the profile, then lets events pass to the game; when the shell takes it back, it withdraws the events from the game, then restores the profile InputPlumber had given the controller. The mappings are added to that profile, which holds others (back paddles, dials, the quick button of [0012](0012-shell-protocol-input-and-outputs.md)), and are recognised by name, so that a restarted compositor takes out what the one before it left. While every button is seen as itself, no profile is loaded at all.
- **The engine manifest places the buttons of each system**: `[buttons.<system>.original]` names the button at each position. The matching layout follows from it and from the labels: a button goes to the one with the same mark. `[buttons.<system>.matching]` places those whose mark no controller has: C and Z of the Mega Drive go to the right and left shoulders.
- **A controller without the console's marks keeps the original layout**: one with crosses and circles, for a console other than the PlayStation, and one whose family is unknown. Nothing matches there, and guessing would move buttons for no reason.
- **The setting** is "Buttons in games", in Settings > Controllers: "Original layout" (default) or "Matching labels". It belongs to the console, not to a profile, like every setting of controllers ([0029](0029-player-profiles.md)).
- **A game may have its own layout**, in its options: the setting (default), either of its two values, or a layout the player makes, which holds one position for each button of the console, whatever the controller. Two buttons never share a position: a button put where another is trades places with it. The player chooses by the buttons of the controller in hand, what each does in the game, and not by those of the console, as the Switch, the PlayStation 5 and the Xbox do. The layout is kept by game id beside the setting. The manifest says which buttons there are; a layout that does not have exactly those is not used.

"The button follows its label" of [0009](0009-inputplumber-and-standard-hardware-knowledge.md) keeps its meaning for the shell: InputPlumber's capability maps give positions, and hints show the label at that position.

**Positions have one meaning, set where the names enter.** InputPlumber's `North` is the X of an Xbox controller, the left button, and its `West` the Y, the top one, as in the kernel's xpad driver; the kernel's gamepad specification, and its drivers for Sony's and Nintendo's controllers, mean the positions these words say. So:
- the compositor translates InputPlumber's names, in the profiles it writes and in the reports of the controller test;
- the game host reads `BTN_NORTH` as the left button and `BTN_WEST` as the top one, except on a virtual gamepad of Sony's, which the kernel's own driver reads: SDL has the same rule;
- another patch gives the Pro Controller, the right Joy-Con, a pair of them and the Super Nintendo controller the map InputPlumber already has for the DualShock 4.

One controller is known to be left out: InputPlumber names the X and Y of the Flydigi Vader 4 Pro the other way round, and nothing at hand says whether its driver or its map is wrong.

InputPlumber reserves a target button for the source button that pressed it until that source releases it. A profile that changes while a button is held breaks the pair, and the target would stay reserved for ever. A patch of the image's build frees every reservation when a profile is loaded.

## Alternatives rejected
- **In the game host**: it does not know the labels of the controller behind each virtual gamepad, and PC games have no game host.
- **In the options of each core**: per core, with their own names and limits, and nothing for PC games.
- **In Wine or SDL mappings**: they name a controller by its product id, and controllers with different labels get virtual gamepads with the same one: an Xbox and a Switch Pro controller, for example.
- **Keep the profile loaded in the shell too, and undo it there**: every action would depend on the last game, and a crash between the two would leave the menus with exchanged buttons.
- **Exchange A and B in the menus as well**: another question, the meaning of confirm, which [0044](0044-confirm-follows-the-controller.md) answers. The setting is about games.

## Consequences
- A change of focus costs one more method call per controller when a layout is in use. The two are ordered for the game: it sees no event under a wrong profile. The shell may see one, in the milliseconds between the change of mode and the profile's return.
- When InputPlumber refuses a change, or does not answer for two seconds, the change is made again after a second, until it succeeds. A game whose profile is refused gets its events all the same, under the profile before it: a wrong button is better than none. A game whose events cannot be withdrawn keeps its profile until they are. A change nobody answers holds the game's events for as long as InputPlumber hangs, as it did before; level 2 does not cover it.
- InputPlumber releases every button of its virtual gamepad when a profile is loaded, so nothing stays held in the game.
- The layout of one game is the same request with other data: the compositor does not know which setting it comes from.
- A new engine manifest places the buttons of its systems; `cargo xtask cores check` asks for it.
- Level 1 covers the layouts and the profiles written, level 2 when they are loaded, against a fake InputPlumber. Unverified until level 3: real events through a loaded profile, and the buttons of each controller, which are known from the sources of the kernel and of InputPlumber.

## What would change it
- InputPlumber gaining a remapping per target or per client, which would make the profile's return needless.
- A game that reads the physical controllers itself, past InputPlumber.
