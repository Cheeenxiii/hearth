# 0012: Controller labels, primary output, idleness and HOME keys in the shell protocol

Status: accepted (2026-12-21), amended by [0026](0026-display-switching-without-dialogs.md): the primary output is sent with the enabled outputs in `configure_outputs`, and the choice is stored under the display identity. Extended by [0038](0038-home-goes-home.md): HOME goes home, its hold and `quick` open the menu. Extends [0011](0011-input-focus-in-the-compositor.md); answers open questions 1, 4, 5 and 6 of the [design](../design/README.md#open-questions).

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
- **Idleness** (M4). The compositor provides `ext-idle-notify-v1` to the shell. Activity is every input the compositor sees: keyboards, touch screens, and every InputPlumber device's input in every intercept mode. In pass mode the compositor does not receive controller events, so it watches the readability of InputPlumber's target gamepads (read only, without grabbing, through the logind session) as activity (unverified: that the session may open those devices). Until M4 no idle notification is offered.
- **HOME from every device.** The keyboard's Super key is taken from the keyboard stream, like the system keys, and sent to the shell as the `guide` action, whatever has focus. The controller quick button is forwarded as the `quick` action whatever has focus, like `guide`, and the compositor reasserts the intercept mode after it. How the button reaches the compositor in pass mode is unverified, and is settled in the image work against the Steam Deck controller twin: InputPlumber's `SetInterceptActivation(activation_events, target_event)` is a per-device D-Bus method that may set a single activation, replacing Guide's; and InputPlumber's Steam Deck profile may map the quick button to a Guide chord, which would arrive as `guide`. The way kept is the one that leaves Guide intercepted: a profile or capability map making the quick button emit an event InputPlumber intercepts in pass mode, or, if one activation can list both buttons, the compositor setting it on each device as it appears.

## Alternatives rejected
- **Labels read from InputPlumber's device name or profile name in the shell or the compositor**: code naming controllers, which 0009 forbids; and the shell would need a bus connection to InputPlumber.
- **The compositor storing the primary output choice**: a second owner of a user setting next to the shell's settings.
- **The shell guessing idleness from its own input**: wrong during play, exactly when blanking matters.
- **Super mapped by the shell**: the shell does not have keyboard focus during play.

## Consequences
- The image ships hwdb entries setting `HEARTH_BUTTON_LABELS`, and the quick button's route in pass mode once settled.
- Level 2 covers the primary output choice and the forwarding of `quick`; level 1 covers when `button_labels` is sent, the property lookup and Super's detection. The udev lookup needs real devices and Super a keyboard: both are verified at level 3.

## What would change it
InputPlumber exposing the controller family or a layout on D-Bus would replace the hwdb property.
