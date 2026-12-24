# 0044: Confirm is the button the controller's maker uses, unless the player keeps the bottom one

Status: accepted (2026-12-23). Extends [0012](0012-shell-protocol-input-and-outputs.md) (hints), [0034](0034-button-layouts-of-games.md) (which left this question open) and [0041](0041-recipes.md) (what an app gets and is told)

## Context
Hearth confirms with the bottom face button and goes back with the right one, on every controller. On a Nintendo controller the bottom button is marked B and the right one A, and a Switch confirms with A. Its players press the wrong button in every menu, although the hints name the right one.

The project owner wants Hearth to follow the Switch there, with an option to keep the same place on every controller.

What each part knows:
- Only the compositor knows the marks of each controller, and it turns InputPlumber's events into `accept` and `back` ([0011](0011-input-focus-in-the-compositor.md)). The shell and the recovery client get these actions, never the buttons.
- The shell knows only the marks of the controller last used, and two players may hold different ones.
- An app reads InputPlumber's virtual gamepads itself and does not know the controller behind each ([0023](0023-controllers-in-the-shell-protocol.md)).

## Decision
**On a controller marked `nintendo`, the right button is `accept` and the bottom one `back`. On every other, unknown ones included, it is the other way round.** The setting "Confirm button" keeps the bottom button on every controller.

- **The compositor applies it**, per controller, where an event becomes an action. So every client agrees without a rule of its own: home, first boot, the installer, the on-screen keyboard, the menus over a game and the recovery client. Two different controllers each answer by their own marks.
- **Only these two buttons move.** The left and top ones keep their place, as `context` and `action`. A keyboard's Enter and Escape are not concerned.
- **A press keeps its meaning until its release.** The action is chosen when the button goes down. A setting changed by the button that is still held, or marks that become known meanwhile, count from the next press.
- **The shell owns the setting** and sends `hearth_shell_v1.set_confirm_button(choice)`, `follow` or `bottom`, after every bind and at each change. Like the buttons of games, it outlives the shell in the compositor and is not stored there. Until a shell has sent it, the choice is `follow`. The recovery client therefore has the player's choice when the shell ran since the compositor started, and the default otherwise.
- **The hints come from the same place.** The compositor sends the event `confirm_button(place)`, `bottom` or `right`, for the controller the hints are for, on bind and at each change, ahead of `button_labels` when both change. A client draws `accept` with the glyph of that place, and `back` with that of the other. It never deduces the place from the marks, so a hint cannot disagree with the button of that controller. The hints are for the controller last used and, until one has been, for the one of player 1: a console that starts with a Nintendo controller names the right button from its first screen.
- **The setting** is in Settings > Controllers, belongs to the console and not to a profile ([0029](0029-player-profiles.md)), and always shows, even with no Nintendo controller connected.
- **Games are not concerned.** Their buttons follow [0034](0034-button-layouts-of-games.md) alone, and the controller test reads the buttons themselves; its stream tells first which one confirms, as the other leaves the page ([0023](0023-controllers-in-the-shell-protocol.md)).

**An app always confirms with the bottom button it reads.** The rule belongs to the console, so the console applies it there too. While an app has the focus, the controllers whose right button confirms have the profile of 0034 that exchanges the two; the shell sends it with `set_game_buttons`, for the `nintendo` marks, before it shows the app. This is right for each of two different controllers, and for a program that knows nothing of Hearth.
- For its hints alone, an app is told which button the player presses to confirm: the placeholder `{confirm_button}` and the line `confirm_button <place>`, `bottom` or `right`, beside those of `button_labels`, sent when it connects and at each change. It draws that button, and exchanges nothing itself.
- `org.hearth.Game1` gains the property `ConfirmButton`, written as `ButtonLabels` is. With two different controllers it has the same limit: it is that of the one the shell last heard. A hint can then be late; the buttons are right.
- An app that is told nothing, on an earlier Hearth or elsewhere, takes `bottom`.
- A game is refused the placeholder, as it is `{button_labels}`.

## Alternatives rejected
- **In InputPlumber's profile for each controller**: it is loaded before the player's choice is known, and 0034 would have to undo it for games.
- **In the shell**: the recovery client would need a second copy of the rule, and the shell would have to keep the marks of each controller to read an action.
- **The app exchanges its buttons**: every app would carry the rule, those not written for Hearth would not have it, and with two different controllers it would be wrong for one of them.
- **The confirm button deduced from `button_labels`**: wrong as soon as the player keeps the bottom button.
- **Exchanging the left and top buttons too**: their actions are named in the hints and on the keys of the keyboard, and nobody expects a place for them.
- **Asking at first boot**: the default is what the controller's marks say, and one more step would delay the first game.

## Consequences
- `hearth-shell-v1` gains one request and one event. The shell and the recovery client draw their hints from the event; `HintBar`, in `hearth-design`, gets the place as a property.
- A player who changes from a Nintendo controller to another changes the button that confirms. The hints change at the first press, which can itself be the wrong one. That is why nothing is destroyed on a single press: the dialogs that erase start on "Cancel".
- Level 1 covers the choice of the action, a button held across a change and the controller the hints are for. Level 2 covers the request and the event on bind; the controllers of its fake InputPlumber have no marks, so level 3 has to show the right button confirm, and whether every Nintendo controller has the `nintendo` marks from the image's hwdb.
- The hints name the button of one controller. With two of different marks, the first press of the other one can be the wrong one; at the first boot's controller check, it goes back one step.

## What would change it
- Another maker whose consoles confirm with the right button on the controllers it sells today.
- InputPlumber giving each target the marks of its source, which would let an app draw the hints of each player.
