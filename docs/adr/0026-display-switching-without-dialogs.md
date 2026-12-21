# 0026: Display switching without dialogs

Status: accepted (2026-12-21). Amends [0012](0012-shell-protocol-input-and-outputs.md): `set_primary_output` is replaced by `configure_outputs`. Answers the "New display dialog" of [feedback.md](../design/feedback.md#displays), which is removed.

## Context
A console in a dock changes screen with no question: the television takes over when the dock connects and the built-in screen returns when it disconnects. Hearth's design asked "Use the new display?" in a dialog on connection, deferred it during play, and paused the game and opened the HOME menu when a display disconnected. A dialog on every hotplug is friction for a device meant to be docked and undocked, and a pause on unplugging stops a game that has nowhere to wait: the built-in screen is there to take it.

## Decision
- **Three modes, chosen by the player.** While an external display is connected, the device has a built-in panel and its lid is open (`screen-choice`), the display mode is External, This screen or Both. A game's picture is never duplicated: each of its screens is on exactly one output. In Both the external display is primary and the built-in panel shows the companion, or screen 1 of a two-screen game. With several external displays and a built-in panel, the mode applies to the most recently connected external display and the others stay off; with no built-in panel, the arrangement rules apply as before.
- **Two places, one setting.** A "Screen" value row in the HOME menu, present only under `screen-choice`, and the same setting in Settings > Display. This is the one deliberate exception to "one place per setting" ([experience.md](../design/experience.md#principles)): switching display is a quick action as well as a setting.
- **Hotplug is docking.** No dialog and no pause, whatever is on screen. On connection the mode remembered for that display applies, External for a display never seen; on disconnection the built-in panel comes back at once, and an output that returns during sleep or within 5 s of waking (a timer in the shell's Rust state) has its remembered mode restored with no notice, accepting one brief switch. One notice names the display now shown, only when the picture moves. The "New display" dialog, the "Display disconnected" pause and their graph nodes and events are removed.
- **Memory per display**, keyed on the EDID make, model and serial, or on the connector name for a display with no EDID; a collision between identical displays is accepted. It keeps the 16 most recently used displays and forgets the oldest. It belongs to the shell's settings.
- **The lid.** With an external display connected, a closed lid disables the built-in panel (the mode is External while it is closed) and does not sleep the console (`HandleLidSwitchDocked=ignore`). The lid stays logind's: the shell's only role is the display mode while the lid is closed and docked, and it never requests sleep for the lid.
- **Screen arrangement stays**, for machines with no built-in panel and several external displays.
- **The compositor contract** ([multi-screen.md](../design/multi-screen.md#compositor-contract)): one atomic `configure_outputs` request carrying the enabled outputs and the primary, answered by an event; a `built_in` flag on each output from its connector type (eDP, LVDS, DSI) with a device-profile override; outputs identified by EDID make, model and serial and by connector name; hotplug policy in the shell; the invariant that when the last enabled output disappears the compositor itself enables the built-in panel, or else the first connected output, and reports it, so that a hung or restarting shell never leaves a black screen; with no shell bound, a new external display becomes primary and the built-in panel stays on. A game keeps running through a change: its picture is never duplicated, the last frame held until the new output's first frame, audio following the active display with headphones winning, "Original screen" settling again from the new output's panel kind.
- **The HOME menu** moves to the right of the screen, with Sleep first, then Volume, Brightness and Screen; its header shows the status bar's right group (Wi-Fi when connected, battery, time) in its place, and its bottom row the display-mode icon and the hints. Home loses its hero: a small title follows the focused tile, play time lives in the game options panel, the status area shows Wi-Fi (only when connected), battery and time, and the controllers and the display-mode icon sit at the bottom left.

## Alternatives rejected
- **Keep the dialog, remember the answer**: the first connection of every display still interrupts, and a deferred dialog during play appears at an arbitrary later moment.
- **Always External, no mode**: a player who wants the built-in screen while docked (a second player, a dim room) has no way.
- **Mirroring**: a game would render once and scale to two outputs of different size and refresh; a resolution or refresh change then costs both. Each screen of a game on exactly one output keeps its picture exact.
- **Compositor-side policy**: a second owner of a user setting, against [AGENTS.md](../../AGENTS.md) principle 7, and the memory needs the shell's settings. Only the invariant that an output is always enabled lives in the compositor, because a shell that hangs cannot hold it.
- **A shell-requested sleep for the lid**: the lid stays logind's; a second path to sleep is a second owner.
- **Pausing on disconnect**: nothing is lost by moving a running game to the built-in panel, so the pause only interrupts.

## Consequences
- The navigation graph loses the node "New display" and the global events `new-display` and `display-disconnected`, and gains the event `display-changed`, the condition `screen-choice`, the HOME menu's Sleep entry and Screen row.
- The HOME menu node now sends a power request (Sleep), so it holds B and HOME while logind answers, as the power menu does; its Screen row is held too, since it changes outputs.
- The HOME menu's power menu lists Restart and Power off only: Sleep is the menu's first entry.
- `hearth_shell_v1` gains `configure_outputs` and the output properties; `set_primary_output` goes. Level 2 covers the atomic request and its answer; the atomic commit on real drivers is verified at level 3 or 4.
- Games through Proton that do not handle a resize are an open question ([multi-screen.md](../design/multi-screen.md#open-questions)). The lid's sleep after the last external display goes is logind's, unverified ([technical-needs.md](../design/technical-needs.md#logind-configuration)).

## What would change it
Evidence that games or panels cope badly with the change of output size without a pause would bring the pause back for those games only.
