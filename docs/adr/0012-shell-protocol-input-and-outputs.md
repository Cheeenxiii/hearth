# 0012: Controller labels, primary output, idleness and HOME keys in the shell protocol

Status: accepted (2026-12-21), amended (2026-12-22), also by [0026](0026-display-switching-without-dialogs.md): the primary output is sent with the enabled outputs in `configure_outputs`, and the choice is stored under the display identity. Extended by [0038](0038-home-goes-home.md): HOME goes home, its hold and `quick` open the menu; and by [0041](0041-recipes.md#dimming-and-sleep): idleness and button labels while an app is in front, the only program whose gamepads are watched until secondary outputs are blanked during play; and by [0044](0044-confirm-follows-the-controller.md): the button that confirms is sent beside the labels; and by [0058](0058-home-by-touch.md): the touch screen and the keyboard that folds. Extends [0011](0011-input-focus-in-the-compositor.md); answers open questions 1, 4, 5 and 6 of the [design](../design/README.md#open-questions).

## Context
The shell draws everything the player sees but opens no input device and does not see the outputs' hardware. Four design needs depend on facts only the compositor holds:

1. Button hints show the label printed on the button. The labels depend on the controller family, which only InputPlumber's devices reveal, and only the compositor talks to InputPlumber.
2. The primary output is the first connected one. A device whose two panels are enumerated in the wrong order needs a choice the player makes in the shell.
3. Secondary outputs should blank when the player is idle. During play the shell receives no input, so it cannot tell.
4. HOME must work from every input device. The controller quick button (the Steam Deck's "...") and the keyboard's Super key reach the game while it has focus.

## Decision
`hearth-shell-v1` carries all four, and the compositor stays the only owner of the input and output state behind them.

- **Button labels.** The compositor sends `button_labels(layout)` on bind and whenever the controller the player last used has another layout. The layout is `position` (unknown: hints use position glyphs), `xbox`, `playstation` or `nintendo`. It comes from hardware knowledge in a standard place ([0009](0009-inputplumber-and-standard-hardware-knowledge.md)): the udev property `HEARTH_BUTTON_LABELS` of the composite device's source devices (InputPlumber's `SourceDevicePaths`), set by udev hwdb entries the image ships. No code names a controller. The last used controller is the one whose input last reached the shell; in pass mode only HOME and the quick button reach it, so the labels follow the controller the player uses in the shell, which is where hints are shown.
- **Primary output.** The shell sends `set_primary_output(output)` with a `wl_output`, or null for the default. The compositor uses that output as primary while it is connected, and the first connected output otherwise; `primary_output` follows every change. The shell owns the setting, persists it by connector name and sends it after every bind. The compositor holds the last request until the next one or until that output is disconnected, across shell restarts, so a game does not move while the shell restarts.
- **Idleness**. The compositor provides `ext-idle-notify-v1` to the shell. Activity is every input the compositor sees but the power key, whose press must not light a screen that it turns off, and the keys of a keyboard that is off ([0058](0058-home-by-touch.md)): keyboards, touch screens, and every InputPlumber device's input in every intercept mode. In pass mode the compositor does not receive controller events, so it reads InputPlumber's target gamepads (without grabbing, through the logind session) and counts a press, a pushed stick or a pulled trigger as activity, not the drift of a stick; only an app needs it ([0041](0041-recipes.md)), since no idle timer runs over a game (unverified: that the session may open those devices). Until "Breadth and dual screen" no idle notification is offered.
- **HOME from every device.** The keyboard's Super key is taken from the keyboard stream, like the system keys, and sent to the shell as the `guide` action, whatever has focus. The controller quick button is forwarded as the `quick` action whatever has focus, like `guide`.
  - Amended 2026-12-22, from InputPlumber's source at the commit the image pins: a patch in `image/inputplumber/patches` adds to InputPlumber's default profile, which it loads for every controller, a mapping of the `QuickAccess` button to the D-Bus event `ui_quick`. InputPlumber sends such an event to its D-Bus target in every intercept mode, never to the virtual gamepad, and changes no mode for it, so the compositor has no mode to reassert after it. Without the mapping, some virtual gamepads turn the button into a Guide chord with a face button, which the game reads. Not seen on hardware yet.
  - Rejected: `SetInterceptActivation`, since a list of two buttons is a chord of both and a single one takes Guide's place; and mapping the button to Guide, which makes the two buttons one and has the quick button act on release.

## Alternatives rejected
- **Labels read from InputPlumber's device name or profile name in the shell or the compositor**: code naming controllers, which 0009 forbids; and the shell would need a bus connection to InputPlumber.
- **The compositor storing the primary output choice**: a second owner of a user setting next to the shell's settings.
- **The shell guessing idleness from its own input**: wrong during play, exactly when blanking matters.
- **Super mapped by the shell**: the shell does not have keyboard focus during play.

## Consequences
- The image ships hwdb entries setting `HEARTH_BUTTON_LABELS`, and the patch of InputPlumber's default profile that routes the quick button.
- Level 2 covers the primary output choice and the forwarding of `quick`; level 1 covers when `button_labels` is sent, the property lookup and Super's detection. The udev lookup needs real devices and Super a keyboard: both are verified at level 3.

## What would change it
InputPlumber exposing the controller family or a layout on D-Bus would replace the hwdb property.
