# Interaction

## Actions

The shell receives semantic actions from the compositor ([`hearth-shell-v1`](../../protocols/wayland/hearth-shell-v1.xml)); which physical button produces which action belongs to InputPlumber profiles ([ADR 0011](../adr/0011-input-focus-in-the-compositor.md)). Meaning in the shell; what each action does on each screen, focus, Back and HOME are specified in [navigation.md](navigation.md):

| Action | Hint label | Meaning |
|---|---|---|
| `accept` | A | Activate the focused element. The bottom face button, or the right one of a Nintendo controller ([Confirm button](#confirm-button)) |
| `back` | B | Go back one level ([Button grammar](navigation.md#button-grammar)). The other one of these two buttons |
| `option` | ≡ | Options of the focused game (game options panel); nothing elsewhere |
| `action` | Y | The screen's single action: sort and filter in the library, edit the focused profile in Profiles, back to the layout of Settings for the [buttons of a game](content.md#buttons-of-a-game); nothing elsewhere |
| `context`, `select` | | No effect, but for `context` in text entry |
| `up`, `down`, `left`, `right` | | Move focus; adjust a focused value with left and right |
| `l1`, `r1` | L, R | Previous, next tab |
| `l2`, `r2` | two glyphs, L2 and R2 | Previous, next jump: by letter or by page ([Button grammar](navigation.md#button-grammar)) |
| `guide` | ⌂ | HOME. Pressed: goes home ([HOME](navigation.md#home)). Held: opens [quick access](experience.md#quick-access); closes it when open |
| `quick` | ··· | Opens and closes quick access, as a hold of HOME does (the Steam Deck's ··· button); no other meaning |

A press acts on press, except `guide` ([Holding HOME](#holding-home)). Keyboard keys from keyboards InputPlumber does not manage map to the same actions: arrows, Enter (accept), Escape (back), Super (guide). While a game has keyboard focus, these keys go to the game, except Super, which the compositor always sends to the shell as `guide` ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md)).

While text entry shows, the buttons type ([keyboard.md](keyboard.md#controller)), and so do the keys of a connected keyboard.

## Confirm button

A Nintendo controller confirms with A, on the right, and goes back with B, at the bottom, as on a Switch; every other controller confirms with its bottom button and goes back with the right one. "Confirm button", in [Settings > Controllers](content.md#controllers), keeps the bottom button on every controller. The compositor applies it to each controller, so every screen agrees, first boot, the installer, the on-screen keyboard and the failure screen included; it also says which button confirms, and hints show that one ([ADR 0044](../adr/0044-confirm-follows-the-controller.md)). Games keep their own buttons.

These pages call A the button that confirms and B the one that goes back, wherever they are.

## Button glyphs

Hint glyphs are [Kenney Input Prompts](assets.md) images (the ButtonGlyph component) for the active controller family. The family comes from `button_labels` ([ADR 0012](../adr/0012-shell-protocol-input-and-outputs.md)). While the right button confirms, `accept` and `back` trade their glyphs:

| Family | `accept` | `back` | `option` | Left and right | Up and down |
|---|---|---|---|---|---|
| `xbox` | `xbox_button_a` | `xbox_button_b` | `xbox_button_menu` | `xbox_dpad_horizontal_outline` | `xbox_dpad_vertical_outline` |
| `nintendo` | `xbox_button_b` | `xbox_button_a` | `switch_button_plus` | the same | the same |
| `playstation` | `playstation_button_cross` | `playstation_button_circle` | `playstation5_button_options` | the same | the same |
| `position` (unknown) | `switch_buttons_down_outline` | `switch_buttons_right_outline` | `xbox_button_menu` | the same | the same |

The keys of the [on-screen keyboard](keyboard.md#controller) and the ends of the tabs show the buttons that press them:

| Family | `context` | `action` | L1, R1 | L2, R2 | `option` |
|---|---|---|---|---|---|
| `xbox` | `xbox_button_x` | `xbox_button_y` | `xbox_lb`, `xbox_rb` | `xbox_lt`, `xbox_rt` | `xbox_button_menu` |
| `nintendo` | `xbox_button_y` | `xbox_button_x` | `switch_button_l`, `switch_button_r` | `switch_button_zl`, `switch_button_zr` | `switch_button_plus` |
| `playstation` | `playstation_button_square` | `playstation_button_triangle` | `playstation_trigger_l1`, `playstation_trigger_r1` | `playstation_trigger_l2`, `playstation_trigger_r2` | `playstation5_button_options` |
| `position` | `switch_buttons_left_outline` | `switch_buttons_up_outline` | as `playstation` | as `playstation` | `xbox_button_menu` |

The page of the [buttons of a game](content.md#buttons-of-a-game) shows those of both tables, `xbox_dpad` for the directions, and these:

| Family | L3, R3 | `select` |
|---|---|---|
| `xbox` | `xbox_ls`, `xbox_rs` | `xbox_button_view` |
| `nintendo` | the same | `switch_button_minus` |
| `playstation` | `playstation_button_l3`, `playstation_button_r3` | `playstation5_button_create` |
| `position` | as `playstation` | `xbox_button_view` |

The [controller test](content.md#controller-test) shows each direction of the D-pad by itself, `xbox_dpad_up_outline`, `xbox_dpad_down_outline`, `xbox_dpad_left_outline` and `xbox_dpad_right_outline`, on every family. Its hint for HOME is `xbox_guide` for `xbox` and `switch_button_home`, a house, for every other family: the set does not draw PlayStation's.

`context` is the left face button and `action` the top one, on every controller ([ADR 0034](../adr/0034-button-layouts-of-games.md)). Read in the sources, not tried on a controller.

A, B, X and Y are the same drawings in the set's Xbox and Nintendo Switch folders, so one file of each serves both. Xbox's LS and RS serve for Nintendo's sticks too, whose pressed drawings do not fit the square of a glyph. The generic set has no glyph that tells one face button from another; the four buttons with one filled show the position on any controller. It has none for the shoulder buttons either, so an unknown controller shows L1, R1, L2 and R2. First boot names the confirm button by its glyph, never by a letter in text. One glyph stands for one button: L2 and R2 are two glyphs, never one combined label. Directional hints use the D-pad glyph from Kenney Input Prompts (horizontal or vertical variant), never arrow characters. A hint never names an action that nothing can perform: a hint appears only when the focused element or the screen accepts that button ([Button grammar](navigation.md#button-grammar)).

## Touch

To build ([ADR 0058](../adr/0058-everything-by-touch.md)); text entry has its own rules ([keyboard.md](keyboard.md#touch)). Every journey completes by touch alone.

| Gesture | Effect |
|---|---|
| Tap an element that can have the focus | The focus moves to it, then it does what A does on it |
| Tap an arrow of a row whose value cycles | The value moves one step that way, as with left or right. The rest of the row only takes the focus. While touch was the last to act, the arrows show on every such row, and not on the focused one alone |
| Tap a field of a date or a time being edited, or the arrow over or under it | That field is edited; its value moves one step |
| Tap a tab | That tab opens |
| Drag on the bar of a level | The level follows the finger |
| Tap a hint | Its button is pressed: how a finger goes back and opens options. Where a screen draws an action in a control of its own, as the library's sort and filter, that control takes the tap |
| Drag a list | It scrolls, and the focus stays where it is. It stops at its ends, and goes on by itself when the finger lifts while moving |
| Swipe up from the bottom edge | Home, as a press of HOME |
| Swipe down from the top edge | Opens or closes quick access, as `quick` |

- **When a tap acts.** On the lift of a finger that has not left the element nor moved further than `touchSlop`; a finger that did scrolls or does nothing. The element is drawn pressed as soon as the finger lands.
- **One finger at a time.** A second finger on a screen does nothing until the first one lifts; the on-screen keyboard takes several.
- **Outside.** A tap beside a panel or a menu that B closes closes it. Beside a dialog that asks a question it does nothing.
- **Focus.** Its ring and its fill are not drawn while touch was the last to act. The first direction or A brings them back where the focus is and does nothing else, and scrolls the list to it.
- **Hints.** While touch was the last to act, a hint is its label without a glyph, in the shape of a button. Every screen that B leaves shows Back, and an action left without a hint for want of room has one, as fewer hints are needed: those of directions, jumps and holds go, since a finger scrolls and points instead. A key of the keyboard counts as a controller here.
- **Steps that wait for a controller.** In the check of the [first boot](lifecycle.md#first-boot), [Change player order](content.md#change-player-order) and the [controller test](content.md#controller-test), a finger can go back, and go on where the step allows it, but never stands for the press of a controller: no row shows "Responds" and no number is given for it.
- **Sizes.** What a finger takes is at least `touchTarget` high and wide, also where the drawing is smaller, and two of them never overlap.
- **Edges.** The gestures belong to the primary output, never to another display or a [device that serves as one](../adr/0047-a-phone-as-second-screen.md). Their strips are `touchEdge` high. A finger that lands in one is held back for at most 300 ms, a constant of the compositor. If it goes `touchSwipe` inwards in that time, it is the gesture, and nothing under it hears of it. The wait ends early when it lifts, moves `touchSlop` along the edge first, or another finger lands; then, as at the end of the 300 ms, the screen or the game gets it from where it landed, with its moves.
- **Sound.** A tap sounds as the same action of a controller does; the move of the focus that comes with it is silent.

## Built-in keyboard

To build ([ADR 0058](../adr/0058-everything-by-touch.md)). "Built-in keyboard", in Settings > Controllers, shows only on a machine that has one. On Automatic, the keyboard is off while the machine says it is folded back, and comes back as the machine is opened; on Off, it is off; on On, the posture changes nothing. Off, a key that was held is released, and no key acts, in Hearth or in a game. In every case it stays on while no touch screen of the primary output and no controller can drive the interface. Nothing announces the change: what the player did with the machine says it.

## Navigation repeat

A held direction moves once on press, again after 400 ms, then every 80 ms; after 1 s held, every 40 ms. These values are constants in Rust, in `hearth-design`, and the state of the program that reads the buttons detects the repeat. The repeat stops on release or when another direction is pressed, which starts its own sequence. Left and right on a row whose value cycles do not repeat, so that a held direction does not run past the values; those of a slider do. Jumps (L2, R2) repeat with the same curve; tabs (L1, R1) do not repeat, so a held shoulder moves one tab. The volume and brightness keys repeat with the same curve, on their own: a held direction and a held level key do not stop each other, and a [change of layer](feedback.md#level-indicator) stops only the direction. Mute does not repeat. In [text entry](keyboard.md#controller) X, L1 and R1 press Backspace, Left and Right and repeat, while L2 and R2 change the keys and do not. Scrolling during repeat follows a spring (`Tokens.scrollSpring`, `Tokens.scrollDamping`) so retargeting keeps velocity; moves are never queued beyond the current target.

## Holding HOME

`guide` has two effects, told apart by the time it is held. The time is a constant of the Rust shell, `HOME_HOLD_MS`, 500 ms:

- released before 500 ms, it acts on that release: home;
- still held at 500 ms, it acts at that instant, without waiting for the release: quick access. The release then does nothing.

Each press has at most one effect. A press that wakes the console, or that is still held when the console sleeps or a game comes to the front, has none. A controller that goes away releases what it held. The hold repeats nothing. Every other button acts on press, `quick` included.

The power key is described in [experience.md](experience.md#power-key).
