"""Generate docs/design/navigation.toml, the navigation graph of docs/design/navigation.md.

The graph is declared below: the system events, then one node per screen, flow state and
layer. Edit it here, then regenerate and check:

    python3 -B tools/navigation/gen.py docs/design/navigation.toml
    python3 -B tools/navigation/check.py docs/design/navigation.toml
"""

import argparse
from dataclasses import dataclass, field, replace

from check import VERSION, atoms, implied

SHELL, FIRST_BOOT, INSTALLER = "shell", "first-boot", "installer"
SETUP = [SHELL, FIRST_BOOT, INSTALLER]

ROOT, START, QUICK_ACCESS, PLAYING = "Home Recent", "Boot", "Quick access", "Playing"
PROGRAM_KEYBOARD = "Keyboard over a program"
ASLEEP, SHUTTING_DOWN = "Asleep", "Shutting down"
MENU_IF_PLAYING = "quick-access-if-playing"
REQUEST_SLEEP = "request sleep from logind"
WAIT_NOTICE = "greyed: notice Wait until <operation> finishes"
CLOSING = "greyed: notice <title> is closing"
CONNECTING = "greyed: notice Connecting…, or Wait for the other device on another row"
NETWORK_SETS_CLOCK = "greyed: notice The network sets the clock"
SWITCHED_OFF = ("greyed: notice Turned off by a switch on this device, or The controller you're using needs "
                "Bluetooth")
WRITES = ["Installer: Installing", "Update (applying)", "Import: Copy"]
SECTIONS = ["Display", "Sound", "Controllers", "Network", "Games", "Storage", "Language and region",
            "System"]
PENDING = "request-pending"
WHO = "Who's playing"


@dataclass
class Action:
    button: str
    on: str | None = None
    when: str | None = None
    target: str | None = None
    effect: str | None = None
    request: str | None = None
    hint: str = ""
    hint_in: str | None = None
    clears_stack: bool = False
    closes_layers: bool = False
    on_return: bool = False


@dataclass
class GlobalEvent:
    event: str
    phases: list[str]
    target: str | None = None
    when: str | None = None
    over: str | None = None
    effect: str | None = None
    closes_layers: bool = False


@dataclass
class Node:
    id: str
    kind: str
    template: str | None
    spec: str
    fresh: str
    ret: str
    back: str | None = "pop"
    home: str | None = "clear"
    menu: str | None = "open"
    phase: str | list[str] | None = None
    flow: str | None = None
    step: int | None = None
    event: str | None = None
    back_reason: str | None = None
    back_hint: str | None = None
    back_inner: str | None = None
    menu_else: str | None = None
    home_reason: str | None = None
    menu_hint: str | None = None
    editing: bool = False
    ended_by_events: bool = False
    slots: bool = False
    ends_with_game: bool = False
    admits: list[str] | None = None
    actions: list[Action] = field(default_factory=list)


def held(*actions):
    """The choices of a node that sends a power request, and the ones that change outputs: each acts only while no
    request is pending. While one is, the choice is greyed with no reason line, no notice and no hint, so the
    graph holds no action for it. The node lists its other choices (those of a write in progress) outside."""
    return [replace(a, when=", ".join(filter(None, [a.when, "not " + PENDING]))) for a in actions]


def accept(on, hint, target=None, **kw):
    return Action("A", on=on, hint=hint, target=target, **kw)


def press(button, hint, target=None, **kw):
    return Action(button, hint=hint, target=target, **kw)


def event(name, target=None, **kw):
    return Action("event:" + name, target=target, **kw)


def screen(id, template, spec, fresh="first", ret="stable-id", **kw):
    return Node(id, "screen", template, spec, fresh, ret, **kw)


def layer(id, template, spec, fresh="first", ret="stable-id", **kw):
    return Node(id, "layer", template, spec, fresh, ret, **kw)


def dialog(id, spec, *actions, pending=False, **kw):
    """A T6 dialog that focuses its safe choice and closes with Cancel or B. A dialog that sends a power request
    holds B, HOME and quick access while it is pending (`pending`), and Cancel is held with its other choices."""
    kw.setdefault("back_hint", "Cancel")
    return layer(id, "T6", spec, "safe-choice", actions=[*actions, *(held(CANCEL) if pending else [CANCEL])], **kw)


CANCEL = accept("button:Cancel", "Cancel", "pop")


def toggle(on_hint, off_hint, when=None, **kw):
    """The two actions of a toggle row: each names the effect A has. `when` is a condition of the row itself."""
    return [accept("row:toggle", on_hint, when=", ".join(filter(None, [when, "not toggled-on"])), **kw),
            accept("row:toggle", off_hint, when=", ".join(filter(None, [when, "toggled-on"])), **kw)]


def text_page_keys(**kw):
    return [press("up-down", "", effect="scroll by line", **kw),
            press("L2", "Page", effect="previous page", **kw), press("R2", "Page", effect="next page", **kw)]


def request(on, hint, kind, when=None, effect=None):
    """A power request, to logind (`sleep`, `power-off` or `restart`) or to systemd (`reset`): the
    prepare-for-sleep or prepare-for-shutdown event shows the result. The node that sends it holds B, HOME
    and quick access until the answer, and lists its choices in `held`."""
    return accept(on, hint, when=when, request=kind, effect=effect or "request " + kind.replace("-", " "))


def letter_jump(**kw):
    return [press("L2", "", effect="previous letter", **kw), press("R2", "", effect="next letter", **kw)]


def language_jump():
    """The language list jumps by letter only when it is longer than one screen."""
    return letter_jump(when="long-list")


EVENTS = [
    GlobalEvent("power-key-short", [SHELL], when="sleep-available, not write-in-progress, not request-pending",
                effect=REQUEST_SLEEP),
    GlobalEvent("power-key-short", SETUP, target="Power menu",
                when="not sleep-available, not write-in-progress, not request-pending, not no-controller",
                over=MENU_IF_PLAYING),
    GlobalEvent("power-key-short", SETUP,
                when="not sleep-available, not write-in-progress, not request-pending, no-controller",
                effect="nothing: nobody can use the power menu"),
    GlobalEvent("power-key-short", [SHELL, INSTALLER], target="Notice", when="write-in-progress",
                effect="the notice Wait until <operation> finishes; nothing else"),
    GlobalEvent("power-key-held", SETUP, target="Power menu",
                when="not write-in-progress, not request-pending, not no-controller", over=MENU_IF_PLAYING),
    GlobalEvent("power-key-held", SETUP, when="not write-in-progress, not request-pending, no-controller",
                effect="nothing: nobody can use the power menu"),
    GlobalEvent("power-key-held", [SHELL, INSTALLER], target="Notice", when="write-in-progress",
                effect="the notice Wait until <operation> finishes; nothing else"),
    GlobalEvent("prepare-for-sleep", [SHELL], target=ASLEEP, when="not write-in-progress",
                effect="logind starts sleep, whoever asked: a Sleep choice, the power key, the sleep timer, the lid",
                closes_layers=True),
    GlobalEvent("prepare-for-shutdown", SETUP, target=SHUTTING_DOWN,
                effect="logind starts a power off or a restart, whoever asked: a request, the long press, UPower"),
    GlobalEvent("shell-start-limit", SETUP, target="Failure",
                effect="during play, deferred until HOME or the game's end; "
                       "the recovery client takes the shell's place"),
    GlobalEvent("idle", SETUP, target="Idle", when="not game-in-front, not launching, not profile-waiting"),
    # Nobody plays a game under the no-controller state.
    GlobalEvent("idle", SETUP, target="Idle", when="no-controller, game-in-front, not launching"),
    GlobalEvent("sleep-timer", [SHELL],
                when="sleep-available, not game-in-front, not launching, not profile-waiting, not write-in-progress",
                effect=REQUEST_SLEEP),
    GlobalEvent("sleep-timer", [SHELL],
                when="sleep-available, no-controller, game-in-front, not launching, not write-in-progress",
                effect=REQUEST_SLEEP),
    GlobalEvent("no-controller", SETUP, target="No-controller state",
                effect="never within 5 s of the first screen or of waking"),
    GlobalEvent("field-enabled", [SHELL], target=PROGRAM_KEYBOARD, when="playing, asks-for-keyboard",
                effect="never within 0.5 s of the focus coming back to an app that had a field"),
    GlobalEvent("field-disabled", [SHELL], effect="nothing but with the keyboard open"),
    GlobalEvent("controller-lost", [SHELL], target="Controller lost", when="game-in-front, not request-pending",
                effect="after waking or an interruption, only once the controllers had the time to come back"),
    GlobalEvent("suspended-game-ended", [SHELL],
                effect="a suspended game exits by itself, or fails and the shell stops it: it is no longer suspended, "
                       "the place on screen stays, and a failure shows its notice"),
    GlobalEvent("stop-failed", [SHELL],
                effect="a suspended game that the player closed is still open: nothing moves, it is suspended again, and "
                       "a change of profile that waited for its end is dropped; notice"),
    GlobalEvent("profile-changed", [SHELL],
                effect="the profile chosen becomes the current one, once no game's unit is left: outside a launch, the "
                       "place stays and Home takes its fresh focus, except under Who's playing, Game options and what opens "
                       "from them, where the focus stays on their game"),
    GlobalEvent("battery-critical", SETUP, target="Battery critical"),
    GlobalEvent("request-refused", SETUP, effect="the matching notice; no node that asked is on the stack"),
    GlobalEvent("drive-removed", [SHELL],
                effect="nothing shows; a node on the stack that reads the drive acts with its own event:drive-removed "
                       "action instead"),
    GlobalEvent("copy-drive-removed", [SHELL], target="Notice", when="not import-on-stack",
                effect="the copy stops as when the drive is removed mid-copy; "
                       "notice USB drive removed · <n> of <total> games imported, which wins over the notice of an "
                       "Update state that reads the same drive"),
    GlobalEvent("update-ready", [SHELL], target="Notice",
                effect="Settings > System > System update opens Ready"),
    GlobalEvent("update-stopped", [SHELL], target="Notice",
                effect="Settings > System > System update opens Stopped"),
    GlobalEvent("notice", SETUP, target="Notice", effect="any other event that has a notice"),
    GlobalEvent("level-key", SETUP, target="Level indicator", when="not quick-access-open"),
    GlobalEvent("secondary-output", [SHELL], target="Companion", effect="an enabled output is not the primary"),
    GlobalEvent("display-changed", SETUP, target="Notice", when="picture-moved",
                effect="a display connects or disconnects, or the lid changes which display shows the picture, and "
                       "the picture moves: notice Now showing on <display name>"),
]

BOOT = [
    screen("Boot", "boot", "lifecycle.md#boot", "none", "none", back="none", home="none", menu="none", phase="boot",
           event="power on or restart",
           back_reason="Nothing acts on the boot scene; presses are not queued.",
           home_reason="Nothing acts on the boot scene.",
           actions=[event("first-screen-ready", ROOT),
                    event("first-boot-incomplete", "first-incomplete-step:First boot",
                          effect="no record: Language; after a USB install, whose installer wrote step 1's record "
                                 "with its language: Controller"),
                    event("removable-boot", "Installer: Language"), event("shell-start-limit", "Failure"),
                    event("no-session", "No session")]),
    screen("No session", "plymouth", "lifecycle.md#unrecoverable-failure", "none", "none", back="none", home="none",
           menu="none", phase="failure", event="no session can run",
           back_reason="Only the power key is read.", home_reason="No program that reads a controller runs."),
    screen("Failure", "recovery", "lifecycle.md#unrecoverable-failure", ret="opener", back="none", home="none",
           menu="none", phase="failure", event="shell-start-limit",
           back_reason="The recovery client has no previous place.",
           home_reason="The recovery client has no menu.",
           actions=[*held(request("row:Restart", "Choose", "restart")),
                    event("request-refused", effect="the screen stays"),
                    *held(accept("row:Factory reset", "Choose", "Failure (confirm)")),
                    event("prepare-for-shutdown", SHUTTING_DOWN,
                          effect="no global event applies in the failure phase: the recovery client follows logind")]),
    Node("Failure (confirm)", "layer", "recovery", "lifecycle.md#unrecoverable-failure", "safe-choice", "none",
         home="none", menu="none", phase="failure", back_hint="Cancel",
         home_reason="The recovery client has no menu.",
         actions=[*held(request("button:Erase", "Erase", "reset", effect="request the factory reset")),
                  event("request-refused", effect="the dialog stays"), *held(CANCEL)]),
    screen(SHUTTING_DOWN, "boot", "lifecycle.md#power-off-and-restart", "none", "none", back="none", home="none",
           menu="none", phase="shutdown", event="prepare-for-shutdown",
           back_reason="No effect once the sequence has started.",
           home_reason="Nothing acts on the boot scene.",
           actions=[event("restart", START),
                    event("shutdown-cancelled", ROOT, when="not first-boot", clears_stack=True,
                          effect="logind gave up; a game not stopped yet is suspended"),
                    event("shutdown-cancelled", when="first-boot",
                          effect="logind gave up; the step of the first boot shows again")]),
]


def import_entry(on, hint, when=None, copying=True, effect=None, **kw):
    """Opening Import: the copy in progress, otherwise the state that the drives mounted lead to. `when` is a
    condition that the entry point adds, `effect` and `kw` what its action adds; `copying` is False where no
    copy can run. A branch that `when` contradicts is left out, and a branch condition that `when` implies is
    not repeated."""
    known = implied(when)
    idle = "not copy-running" if copying else None

    def enter(target, *conds, note=None):
        added = []
        for cond in filter(None, conds):
            (atom, value), = atoms(cond)  # a branch condition is a single atom
            if known.get(atom, value) != value:
                return []
            if atom not in known:
                added.append(cond)
        return [accept(on, hint, target, when=", ".join(filter(None, [when, *added])),
                       effect="; ".join(filter(None, [effect, note])) or None, **kw)]

    return [*(enter("Import: Copy", "copy-running") if copying else []),
            *enter("Import: No drive", idle, "not drive-mounted"),
            *enter("Import: Reading", idle, "drive-mounted", "not several-drives",
                   note="when the scan of the drive has ended, its result replaces Reading at once"),
            *enter("Import: Several drives", idle, "drive-mounted", "several-drives")]


NO_GAME_SUSPENDED = "not game-suspended, not other-game-suspended"
OTHER_GAME_SUSPENDED = "not game-suspended, other-game-suspended"
REMOVABLE = "not game-suspended, not game-closing, not game-drive-away"


def play(on, hint, **kw):
    """Play on a game that is not the suspended one: with two profiles or more it asks who plays first, and that
    dialog leads on as Play does here with one. `kw` is what starting the launch adds."""
    here = "game-runs, not game-drive-away, "
    return [accept(on, hint, when="game-runs, not game-suspended, game-drive-away",
                   effect="notice Connect the drive <name> to play this game"),
            accept(on, hint, "Launching", when=here + NO_GAME_SUSPENDED + ", not several-profiles", **kw),
            accept(on, hint, "Confirm (switch)", when=here + OTHER_GAME_SUSPENDED + ", not several-profiles"),
            accept(on, hint, WHO, when=here + "not game-suspended, several-profiles")]


GAME_ACTIONS = [
    *play("game", "Play"),
    accept("game", "Play", when="not game-suspended, not game-runs", effect="notice This console can't run this game"),
    accept("game", "Resume", PLAYING, when="game-suspended", clears_stack=True),
    press("option", "Options", "Game options", on="game"),
]
GAME_MAPPED = event("game-mapped", PLAYING, clears_stack=True,
                    effect="after HOME during the launch, Home shows instead, the game suspended behind it")
LAUNCH_FAILED = event("game-failed", "pop", effect="return to the screen that launched the game, tile focused; notice")
LAUNCH_STOP_FAILED = event("stop-failed", "pop",
                           effect="the suspended game that had to close first is still open: return to the screen "
                                  "that launched the game, tile focused; notice")
GAME_ENDS = [
    event("game-exited", ROOT, clears_stack=True, effect="notice when it is a failure"),
    event("game-failed", ROOT, clears_stack=True,
          effect="the game cannot go on, though its unit may still run: a pause or resume failed, its picture is gone, "
                 "the supervisor lost it, the drive it installs from is gone, or home came to the front unasked. The "
                 "shell makes sure that the unit ends; notice")]
INSTALLER_HIDDEN = event("installer-hidden", ROOT, clears_stack=True, effect="the installer goes on without a window")
LAUNCH_SLEEP = event("prepare-for-sleep", ASLEEP, closes_layers=True,
                     effect="the launch is cancelled and Asleep replaces it: waking shows the screen that launched "
                            "the game, tile focused")

ADDITIONS_SPEC = "content.md#updates-and-add-ons-of-a-game"
OPENER_GONE = event("opener-gone", "pop", effect="the page closes with the layers it opened; stable focus under it")

DRIVE_GONE = event("opener-gone", "pop", effect="the drive of the game was removed: the dialog closes without acting")


HOME = [
    screen(ROOT, "T1", "experience.md#home", ret="opener", back="none", home="clear", slots=True,
           back_reason="The root of the stack: nothing to go back to. Boundary feedback plays.",
           back_inner="From the system row and from the profile button, B moves focus to the recent row, with the hint "
                      "Back.",
           actions=[*GAME_ACTIONS,
                    event("installer-shown", PLAYING, clears_stack=True,
                          effect="the next window of an installer whose last one was in front, unless the player "
                                 "pressed a button since"),
                    accept("button:Profile", "Open", "Profiles"),
                    accept("tile:Library", "Open", "Home Library", when="more-than-row"),
                    accept("button:Add", "Open", "Add"),
                    accept("button:Settings", "Open", "Settings"),
                    accept("button:Power", "Open", "Power menu", when="not write-in-progress"),
                    accept("button:Power", "Open", when="write-in-progress", effect=WAIT_NOTICE)]),
    screen("Home Library", "T2", "experience.md#library", ret="opener",
           actions=[*GAME_ACTIONS,
                    press("Y", "Sort and filter", "Sort and filter", hint_in="header"),
                    press("L1", "", effect="previous tab; focus on its first tile", hint_in="header"),
                    press("R1", "", effect="next tab; focus on its first tile", hint_in="header"),
                    press("L2", "", effect="previous letter, or page when the sort is not by name"),
                    press("R2", "", effect="next letter, or page when the sort is not by name"),
                    OPENER_GONE]),
    layer("Game options", "T5", "content.md#game-options", ret="opener",
          actions=[accept("entry:Resume", "Choose", PLAYING, when="game-suspended", clears_stack=True),
                   *play("entry:Play", "Choose", closes_layers=True),
                   *toggle("Add to favourites", "Remove from favourites", when="more-than-row",
                           effect="switch Favourite; the panel stays"),
                   accept("entry:Game details", "Choose", "Game details"),
                   accept("entry:Buttons", "Choose", "Game buttons", when="buttons-placed"),
                   accept("entry:Close game", "Choose", "Confirm (close)", when="game-suspended"),
                   accept("entry:Remove game", "Choose", "Remove game", when=REMOVABLE),
                   press("option", "", "pop")]),
    layer("Sort and filter", "T5", "content.md#sort-and-filter",
          actions=[accept("row:choice", "Choose", effect="set the sort or the platform; applied at once"),
                   *toggle("Turn on", "Turn off", effect="switch the Never played filter; applied at once"),
                   accept("row:Reset", "Choose", when="values-changed",
                          effect="restore the default sort and filter; the row hides and stable focus applies"),
                   press("Y", "", "pop")]),
    screen("Game details", "T3", "content.md#game-details", ret="opener",
           actions=[accept("row:Updates", "Choose", "Updates and add-ons", when="additions-listed"),
                    accept("row:Remove game", "Choose", "Remove game", when=REMOVABLE)]),
    screen("Updates and add-ons", "T3", ADDITIONS_SPEC, ret="opener",
           actions=[accept("row:Go back to it", "Choose", "Go back to the previous version",
                           when="previous-version"),
                    accept("row:Delete it", "Choose", "Delete the previous version",
                           when="previous-version"),
                    press("up-down", "", effect="past the rows, scroll the list of what was added by line"),
                    OPENER_GONE]),
    dialog("Go back to the previous version", ADDITIONS_SPEC,
           accept("button:Go back", "Go back", "pop-to:Game details",
                  effect="the game goes back; its saves stay")),
    dialog("Delete the previous version", ADDITIONS_SPEC,
           accept("button:Delete", "Delete", "pop", effect="delete the previous version")),
    screen("Game buttons", "T9", "content.md#buttons-of-a-game", ret="opener",
           actions=[press("left-right", "Adjust", on="row:value", effect="change the layout of the buttons"),
                    press("Y", "Reset", when="values-changed", effect="follow the layout of Settings again"),
                    accept("row:controller-button", "Choose", "Choose a button")]),
    layer("Choose a button", "T6", "content.md#buttons-of-a-game", "current-value", back_hint="Cancel",
          actions=[accept("row:game-button", "Choose", "pop",
                          effect="the button does that in the game, and trades with the one that did")]),
    dialog("Remove game", "content.md#remove-a-game",
           accept("button:Remove", "Remove", "pop-to:Home Recent|Home Library|Storage games|Games drive",
                  effect="delete the game; the layers and pages above the grid, row or list close; stable focus"),
           DRIVE_GONE),
    layer(WHO, "T6", "experience.md#whos-playing", "current-value", back_hint="Cancel",
          actions=[accept("row:choice", "Choose", "Launching", when=NO_GAME_SUSPENDED, closes_layers=True,
                          effect="the chosen profile becomes the current one, then the game starts; the spinner shows "
                                 "on the tile under the layers"),
                   accept("row:choice", "Choose", "Confirm (switch)", when=OTHER_GAME_SUSPENDED,
                          effect="the choice waits for the answer: nothing has changed yet"),
                   event("stop-failed", "pop", when="game-closing",
                         effect="the game it asks about is suspended again: Resume never asks; "
                                "notice"),
                   DRIVE_GONE]),
    dialog("Confirm (switch)", "experience.md#switch-games",
           accept("button:Close and play", "Close and play", "Launching", closes_layers=True,
                  effect="stop the suspended game, make the profile chosen in Who's playing the current one once "
                         "it has ended, then start; the spinner shows on the tile under the layers"),
           DRIVE_GONE, ends_with_game=True),
    dialog("Confirm (close)", "experience.md#close-a-game",
           accept("button:Close game", "Close game", ROOT, when="game-in-front", clears_stack=True, effect="stop the game"),
           accept("button:Close game", "Close game", "pop-layers", when="not game-in-front", effect="stop the game"),
           menu="close-all", menu_else="open", ends_with_game=True),
    screen("Launching", None, "experience.md#start-a-game", "fixed:game", "fresh", back="none", home="launch",
           back_reason="A stray press must not cancel a quick launch, which takes under a second.",
           actions=[GAME_MAPPED,
                    event("one-second", "Launching (spinner)"),
                    LAUNCH_FAILED, LAUNCH_STOP_FAILED, LAUNCH_SLEEP]),
    screen("Launching (spinner)", None, "experience.md#start-a-game", "fixed:game", "fresh",
           back_hint="Cancel", home="launch",
           actions=[GAME_MAPPED, LAUNCH_FAILED,
                    LAUNCH_STOP_FAILED, LAUNCH_SLEEP]),
    screen(PLAYING, "none", "experience.md#states-and-transitions", "none", "fresh", back="none",
           back_reason="The game receives B.",
           actions=[*GAME_ENDS, INSTALLER_HIDDEN]),
    screen(PROGRAM_KEYBOARD, "none", "keyboard.md#over-a-program", "fixed:key:G", back_hint="Close",
           back_inner="Over the accented forms of a letter, B closes them.",
           actions=[press("A", "Type", effect="press the focused key: the program gets what it types"),
                    event("field-enabled", effect="nothing: the keyboard is open"),
                    event("field-disabled", "pop"), *GAME_ENDS, INSTALLER_HIDDEN]),
    layer(QUICK_ACCESS, "T5", "experience.md#quick-access", "fixed:row:Volume", "opener",
          menu="close", phase=SETUP,
          actions=[*held(
              request("entry:Sleep", "Choose", "sleep", "sleep-available, not write-in-progress", REQUEST_SLEEP),
              accept("entry:Keyboard", "Choose", PROGRAM_KEYBOARD, closes_layers=True,
                     when="game-in-front, takes-keyboard, not program-keyboard-open"),
              accept("entry:Change disc", "Choose", "Change disc", when="game-in-front, several-discs"),
              accept("entry:Close game", "Choose", "Confirm (close)", when="game-open"),
              accept("entry:Power", "Choose", "Power menu", when="not write-in-progress"),
              *toggle("Turn on", "Turn off", when="airplane-mode-offered", effect="switch airplane mode"),
              press("left-right", "Adjust", on="row:Screen", when="screen-choice",
                    effect="cycle External, This screen, Both, with no repeat while held; applied once the value has "
                           "rested for 1 s, with no dialog")),
                   press("left-right", "Adjust", on="row:Volume", effect="change the volume in 5 % steps"),
                   press("left-right", "Adjust", on="row:Brightness", when="backlight",
                         effect="change the brightness in 5 % steps"),
                   press("left-right", "Adjust", on="row:Layout", when="two-screens-one-output",
                         effect="cycle the layouts of the two-screen game, including which screen shows"),
                   event("request-refused", effect="the matching notice; the menu stays")]),
    layer("Change disc", "T6", "experience.md#change-disc", "current-value", menu="close-all", ends_with_game=True,
          actions=[accept("row:choice", "Choose", "pop", when="disc-in-drive"),
                   accept("row:choice", "Choose", PLAYING, when="not disc-in-drive", clears_stack=True,
                          effect="put the disc in the drive of the game's console")]),
    layer("Power menu", "T6", "lifecycle.md#power-menu", menu="close-all", menu_else="open", phase=SETUP,
          actions=[*held(request("row:Sleep", "Choose", "sleep", "sleep-available", REQUEST_SLEEP),
                         request("row:Restart", "Choose", "restart"),
                         request("row:Power off", "Choose", "power-off")),
                   event("sleep-timer", when="sleep-available, not write-in-progress, not request-pending",
                         effect=REQUEST_SLEEP + ", after 10 s without a press"),
                   event("write-started", "pop",
                         effect="a copy that waited for its turn has it, and no request is pending any more; notice "
                                "Wait until <operation> finishes"),
                   event("request-refused", effect="the matching notice; the menu stays")]),
    screen(ASLEEP, "none", "lifecycle.md#sleep-and-wake", "none", "none", back="none", home="none", menu="none",
           phase="sleep", event="prepare-for-sleep",
           back_reason="Any input wakes the console and is swallowed.",
           home_reason="Any input wakes the console and is swallowed.",
           actions=[event("wake", "pop", effect="show what the sleep left, focus as it was; a game in front goes on")]),
    screen("Idle", "none", "lifecycle.md#idle", "none", "none", back="none", home="none", menu="none",
           phase=SETUP, event="idle", ended_by_events=True,
           back_reason="Any input restores the screen and is swallowed.",
           home_reason="Any input restores the screen and is swallowed.",
           actions=[event("input", "pop",
                          effect="show the screen that was there; the press is swallowed and reaches no button. The "
                                 "power key is not such an input: its global event acts"),
                    event("gamepad-found", "No-controller state", when="not critical-battery-open",
                          effect="the screen comes back, and the gamepad is paired"),
                    event("gamepad-found", "pop", when="critical-battery-open",
                          effect="the dialog shows again, and the gamepad is paired"),
                    event("controller-connected", "pop",
                          effect="the screen comes back, and the no-controller state closes where it is open"),
                    event("gamepad-answers", "pop",
                          effect="the screen comes back, and the no-controller state closes where it is open"),
                    event("no-controller",
                          effect="nothing: controllers that turn themselves off light no screen; a gamepad in pairing "
                                 "mode, or the power key where it does not ask for sleep, shows the no-controller "
                                 "state, or the critical battery dialog that it waits for"),
                    event("power-key-short", "No-controller state",
                          when="no-controller, not critical-battery-open, not sleep-available, not write-in-progress, "
                               "not request-pending"),
                    event("power-key-short", "pop",
                          when="no-controller, critical-battery-open, not sleep-available, not write-in-progress, "
                               "not request-pending",
                          effect="the dialog shows again"),
                    event("power-key-held", "No-controller state",
                          when="no-controller, not critical-battery-open, not write-in-progress, "
                               "not request-pending"),
                    event("power-key-held", "pop",
                          when="no-controller, critical-battery-open, not write-in-progress, "
                               "not request-pending",
                          effect="the dialog shows again"),
                    event("prepare-for-sleep", ASLEEP, closes_layers=True,
                          effect="Asleep replaces Idle, after the layers close as for any sleep")]),
]

PICTURE_TABS = [press("L1", "", effect="previous tab; focus on its first picture", hint_in="header"),
                press("R1", "", effect="next tab; focus on its first picture", hint_in="header")]
PROFILES = [
    screen("Profiles", "T2", "content.md#profiles", "current-value",
           actions=[accept("row:choice", "Choose", ROOT, when="profile-current", clears_stack=True,
                           effect="a change of profile that waits is dropped; an open game stays suspended"),
                    accept("row:choice", "Choose", when="not game-open, not profile-current",
                           effect="the focused profile becomes the current one, once no game's unit is left"),
                    accept("row:choice", "Choose", "Confirm (switch profile)", when="game-open, not profile-current"),
                    accept("tile:Add a profile", "Open", "Add a profile", when="not profiles-full"),
                    press("Y", "Edit", "Profile page", on="row:choice"),
                    event("profile-changed", ROOT, clears_stack=True,
                          effect="the profile chosen is the current one")]),
    dialog("Confirm (switch profile)", "content.md#profiles",
           accept("button:Close and switch", "Close and switch", "pop",
                  effect="stop the suspended game; the chosen profile becomes the current one once it has ended"),
           ends_with_game=True),
    screen("Profile page", "T3", "content.md#profile-page", ret="opener",
           actions=[accept("row:Name", "Choose", "Text entry"),
                    accept("row:Picture", "Choose", "Profile picture"),
                    accept("row:Delete profile", "Choose", "Delete profile",
                           when="several-profiles, not profile-in-game")]),
    screen("Profile picture", "T2", "content.md#pictures", "current-value",
           actions=[accept("row:choice", "Choose", "pop", effect="the profile takes the picture"), *PICTURE_TABS],
           phase=[SHELL, FIRST_BOOT]),
    screen("Add a profile", "T2", "content.md#pictures",
           actions=[accept("row:choice", "Choose",
                           effect="create a profile with the picture and a default name; nothing while one is being "
                                  "created"),
                    event("profile-added", "Text entry",
                          effect="the entry starts with the default name; the profile's tile is the stored focus of "
                                 "Profiles (stable-id)"),
                    *PICTURE_TABS]),
    dialog("Delete profile", "content.md#delete-a-profile",
           accept("button:Delete", "Delete", "pop-to:Profiles",
                  effect="delete the profile, its saves and its play history; the oldest profile left becomes the "
                         "current one when the current one was deleted; stable focus among the profiles")),
]

SETTINGS_ROWS = [
    ("Button layout", "Button layout"),
    ("Screen arrangement", "Screen arrangement"),
    ("How to prepare a USB drive", "Import help"),
    ("Language", "Language page"), ("Time zone", "Time zone: regions"), ("Date and time", "Date and time page"),
    ("About", "About"), ("Factory reset", "Factory reset (explain)"),
]
BLUETOOTH_OFF = "greyed: notice Bluetooth is off in airplane mode"
SOUND_ROWS = [
    accept("row:Pair headphones", "Choose", "Pairing", when="bluetooth-adapter, not bluetooth-off"),
    accept("row:Pair headphones", "Choose", when="bluetooth-adapter, bluetooth-off", effect=BLUETOOTH_OFF),
    accept("row:audio-device", "Choose", "Headphones page", when="headphones-listed"),
]
CONTROLLER_ROWS = [
    accept("row:controller", "Choose", "Controller page", when="controllers-listed"),
    accept("row:Change player order", "Choose", "Change player order", when="several-controllers"),
    accept("row:Pair a controller", "Choose", "Pairing", when="bluetooth-adapter, not bluetooth-off"),
    accept("row:Pair a controller", "Choose", when="bluetooth-adapter, bluetooth-off", effect=BLUETOOTH_OFF),
]
UPDATE_STEPS = {
    "applying": "update-running",
    "ready": "update-ready, not update-running",
    "stopped": "update-stopped, not update-running, not update-ready",
    "found": "update-found, not update-running, not update-ready, not update-stopped",
    "none": "not update-found, not update-running, not update-ready, not update-stopped",
}
NETWORK_ROWS = [
    accept("row:network", "Choose", when="wifi-on, not network-usable",
           effect="greyed: notice that says why the console can't join it"),
    accept("row:network", "Choose", "Network page", when="wifi-on, network-usable, network-known"),
    accept("row:network", "Choose", "Text entry", when="wifi-on, network-usable, not network-known, network-secured",
           effect="ask for the password"),
    accept("row:network", "Choose", "Joining network",
           when="wifi-on, network-usable, not network-known, not network-secured"),
    accept("row:Other network", "Choose", "Text entry", when="wifi-on", effect="ask for the name of the network"),
]


def forget(when=None):
    return accept("row:Forget this device", "Choose", "Forget device", when=when)


def page(id, spec, *actions, template="T3", fresh="first", **kw):
    """A page opened from a row: it returns to the element that opened the page above it."""
    return screen(id, template, spec, fresh, "opener", actions=list(actions), **kw)


def single_choice(id, spec, on, effect, *actions, target="pop", **kw):
    """A single-choice page: it opens and returns on the current value; A applies it and returns."""
    return Node(id, "screen", "T3", spec, "current-value", "current-value",
                actions=[accept(on, "Choose", target, effect=effect), *actions], **kw)


SETTINGS = [
    screen("Settings", "T3", "content.md#settings",
           back_inner="From the content column, B moves focus to the navigation column; "
                      "B from the navigation column leaves Settings.",
           actions=[accept("row:section", "Choose", when="section-has-focusable-row",
                           effect="enter the content column, as right does"),
                    *(accept(f"row:{row}", "Choose", target) for row, target in SETTINGS_ROWS),
                    *(accept("row:System update", "Choose", f"Update ({state})", when=when)
                      for state, when in UPDATE_STEPS.items()),
                    accept("row:Games on the console", "Choose", "Storage games", when="not own-storage-empty"),
                    accept("row:Saves without a game", "Choose", "Storage saves", when="orphan-saves"),
                    accept("row:games-drive", "Choose", "Games drive", when="games-drive-known"),
                    accept("row:disk", "Choose", "Erase drive", when="disk-to-prepare, not write-in-progress"),
                    accept("row:disk", "Choose", when="disk-to-prepare, write-in-progress", effect=WAIT_NOTICE),
                    *import_entry("row:Import games", "Choose"),
                    press("left-right", "Adjust", on="row:value", effect="change the value of the focused row"),
                    *SOUND_ROWS,
                    *CONTROLLER_ROWS,
                    *NETWORK_ROWS,
                    *toggle("Turn on", "Turn off", when="not switch-blocked", effect="switch the setting"),
                    *toggle("Turn on", "Turn off", when="switch-blocked", effect=SWITCHED_OFF)]),
    page("Controller page", "content.md#controller-page",
         accept("row:Test buttons", "Choose", "Controller test",
                when="controller-connected, not game-open, not game-closing"),
         accept("row:Test buttons", "Choose", when="controller-connected, not game-open, game-closing",
                effect=CLOSING),
         accept("row:Test buttons", "Choose", when="controller-connected, game-open",
                effect="greyed: notice Close <title> to test buttons"),
         forget("device-paired"), OPENER_GONE),
    page("Controller test", "content.md#controller-test", OPENER_GONE,
         fresh="none", menu_hint="Hold for menu",
         home_reason="B may be the broken button on this page, so HOME is hinted as the second way out."),
    page("Headphones page", "content.md#headphones-page", forget(), OPENER_GONE),
    dialog("Forget device", "content.md#forget-a-device",
           accept("button:Forget", "Forget", "pop-to:Settings",
                  effect="forget the device; the dialog and the device page close; stable focus")),
    page("Network page", "content.md#network-page",
         accept("row:Connect", "Choose", "Joining network", when="not network-connected"),
         accept("row:Disconnect", "Choose", "pop", when="network-connected",
                effect="disconnect; the console stays off this network until the player connects to it again"),
         accept("row:Forget this network", "Choose", "Forget network"), OPENER_GONE),
    dialog("Forget network", "content.md#network-page",
           accept("button:Forget", "Forget", "pop-to:Settings",
                  effect="forget the network and its password; the dialog and the network's page close; stable focus")),
    dialog("Joining network", "content.md#joining-a-network",
           event("network-joined", "pop-to:Settings",
                 effect="the dialog and the network's page close; the network's row is the stored focus (stable-id)"),
           event("password-needed", "Text entry", effect="the name typed is found and asks for a password"),
           event("wrong-password", "Text entry", effect="the password again, with the text typed"),
           event("join-failed", "Join failed"), OPENER_GONE),
    layer("Join failed", "T6", "content.md#joining-a-network", back_hint="Cancel",
          actions=[accept("button:Try again", "Try again", "Joining network", when="not network-name-missing",
                          closes_layers=True),
                   accept("button:Try again", "Try again", "Text entry", when="network-name-missing",
                          closes_layers=True, effect="the name again, with the text typed"),
                   accept("button:Cancel", "Cancel", "pop"), OPENER_GONE]),
    screen("Text entry", "T8", "keyboard.md#text-entry", "fixed:key:G", back_hint="Cancel",
          back_inner="Over the accented forms of a letter, B closes them. Otherwise it ends the entry with nothing: a "
                     "join it belongs to is cancelled, a name stays as it was.",
          actions=[press("A", "Type", effect="press the focused key"),
                   event("text-entered", "Joining network", when="text-for-network",
                         effect="the key that ends the entry: the join goes on with the text"),
                   event("text-entered", "pop", when="not text-for-network",
                         effect="the key that ends the entry: the profile takes the text as its name, unless it is the "
                                "name that shows"),
                   OPENER_GONE],
          phase=[SHELL, FIRST_BOOT]),
    page("Button layout", "content.md#button-layout", fresh="none"),
    page("Change player order", "content.md#change-player-order",
         press("A", "Assign", effect="the controller that pressed A takes the next player number"),
         event("all-assigned", "pop", effect="the new order applies; the Change player order row is focused"),
         OPENER_GONE,
         template="T4", fresh="none"),
    page("Pairing", "feedback.md#bluetooth-pairing",
         accept("row:device-with-display", "Choose", "Pairing (confirm)",
                when="not connecting, not pairs-headphones"),
         accept("row:keyboard", "Choose", "Pairing (passkey)", when="not connecting, not pairs-headphones"),
         accept("row:gamepad", "Choose", when="not connecting, not pairs-headphones", effect="pair, trust and connect"),
         accept("row:audio-device", "Choose", when="not connecting, pairs-headphones", effect="pair, trust and connect"),
         *[accept(f"row:{family}", "Choose", when="connecting, not pairs-headphones", effect=CONNECTING)
           for family in ("device-with-display", "keyboard", "gamepad")],
         accept("row:audio-device", "Choose", when="connecting, pairs-headphones", effect=CONNECTING),
         event("paired", "pop",
               effect="the dialog it opened closes; the page that opened pairing returns with the new device's row as "
                      "its stored focus (stable-id)"),
         event("pair-failed", effect="the dialog it opened closes; the device's row shows Couldn't connect; focus stays"),
         OPENER_GONE, template="T4"),
    dialog("Pairing (confirm)", "feedback.md#bluetooth-pairing", accept("button:Pair", "Pair", "pop", effect="pair"),
           event("pair-failed", "pop"), OPENER_GONE),
    dialog("Pairing (passkey)", "feedback.md#bluetooth-pairing", event("pair-failed", "pop"), OPENER_GONE),
    single_choice("Screen arrangement", "multi-screen.md#arrangement", "row:output", "make the output primary",
                  OPENER_GONE),
    page("Storage games", "content.md#storage",
         accept("row:game", "Choose", "Remove game", when="not game-suspended, not game-closing"),
         accept("row:game", "Choose", when="not game-suspended, game-closing", effect=CLOSING),
         accept("row:game", "Choose", when="game-suspended", effect="greyed: notice Close <title> first"),
         OPENER_GONE),
    page("Storage saves", "content.md#storage", accept("row:save", "Choose", "Delete save"), OPENER_GONE),
    dialog("Delete save", "content.md#storage", accept("button:Delete", "Delete", "pop", effect="delete the save")),
    page("Games drive", "content.md#games-drives",
         accept("row:Eject", "Choose", when="games-drive-connected",
                effect="eject the drive, or notice Close <title> first while its game is open"),
         accept("row:Forget this drive", "Choose", "Forget drive", when="not games-drive-connected"),
         accept("row:game", "Choose", "Remove game", when="games-drive-used, " + REMOVABLE),
         accept("row:game", "Choose", when="games-drive-used, not game-drive-away, not game-suspended, game-closing",
                effect=CLOSING),
         accept("row:game", "Choose", when="games-drive-used, not game-drive-away, game-suspended",
                effect="greyed: notice Close <title> first"),
         accept("row:game", "Choose", when="games-drive-used, game-drive-away",
                effect="greyed: the page says to connect the drive"),
         OPENER_GONE),
    dialog("Forget drive", "content.md#games-drives",
           accept("button:Forget", "Forget", "pop-to:Settings",
                  effect="forget the drive and its games; the page of the drive closes"),
           event("opener-gone", "pop", effect="the drive was connected again: the dialog closes without acting")),
    dialog("Erase drive", "content.md#games-drives",
           accept("button:Erase", "Erase", "pop", effect="erase the drive and keep games on it"),
           event("opener-gone", "pop", effect="the drive was removed: the dialog closes without acting")),
    single_choice("Language page", "content.md#language-and-region", "row:language", "apply the language",
                  *language_jump()),
    page("Time zone: regions", "content.md#language-and-region",
         accept("row:region", "Choose", "Time zone: cities"), fresh="current-value", phase=[SHELL, FIRST_BOOT]),
    single_choice("Time zone: cities", "content.md#language-and-region", "row:city",
                  "apply the zone; the region list closes too and the Time zone row is focused", *letter_jump(),
                  target="pop-to:Settings|First boot: Date and time", phase=[SHELL, FIRST_BOOT]),
    page("Date and time page", "content.md#language-and-region",
         accept("row:field", "Edit", "Editing (date/time field)", when="not network-time"),
         accept("row:field", "Edit", when="network-time", effect=NETWORK_SETS_CLOCK)),
    layer("Editing (date/time field)", None, "lifecycle.md#first-boot", ret="none", menu="replace",
          phase=[SHELL, FIRST_BOOT], back_hint="Cancel", editing=True, ended_by_events=True,
          back_inner="B restores the value from before editing, then closes.",
          actions=[press("up-down", "Adjust", effect="change the edited field, with navigation repeat"),
                   press("left-right", "", effect="move to the previous or next field"),
                   press("A", "Keep", "pop", effect="write the value through timedated"),
                   event("network-time-set", "pop", effect="the previous value; the network sets the clock")]),
    page("About", "content.md#about",
         accept("row:Legal notices", "Choose", "Legal notices"),
         accept("row:Open-source licences", "Choose", "Licences")),
    page("Legal notices", "content.md#about", *text_page_keys(), fresh="none"),
    page("Licences", "content.md#about",
         accept("row:component", "Choose", "Licence text"), *letter_jump()),
    page("Licence text", "content.md#about", *text_page_keys(), fresh="none"),
    page("Factory reset (explain)", "lifecycle.md#factory-reset",
         accept("button:Erase everything", "Erase everything", "Factory reset (confirm)"),
         accept("button:Back", "Back", "pop"),
         template="T4", fresh="safe-choice"),
    dialog("Factory reset (confirm)", "lifecycle.md#factory-reset",
           *held(request("button:Erase", "Erase", "reset", "not write-in-progress",
                         "request the factory reset, which restarts")),
           event("request-refused",
                 effect="notice The console couldn't be reset; the dialog stays"),
           accept("button:Erase", "Erase", when="write-in-progress", effect=WAIT_NOTICE), pending=True),
]

HELP = accept("button:How to prepare the drive", "Open", "Import help")
DRIVE_REMOVED = event("drive-removed", "flow-opener", when="read-drive",
                      effect="the drive it reads is gone; notice USB drive removed")
FINISH = accept("button:OK", "OK", "flow-opener")
MANAGE_STORAGE = "row:Manage storage"
MANAGE_WHEN = "not selection-fits, not no-games"
RECIPE_SPEC = "content.md#the-page-of-a-recipe"


def import_state(name, *actions, step=None, fresh="primary-action", **kw):
    return Node("Import: " + name, "step", "T4", "content.md#import", fresh, "opener", back="flow-opener",
                flow="Import", step=step, actions=list(actions), **kw)


IMPORT = [
    screen("Add", "T4", "content.md#add", "usb-drive-if-new-games", "opener",
           actions=[accept("row:Transfers", "Choose", "Transfers", when="transfers-listed"),
                    *import_entry("row:USB drive", "Choose")]),
    screen("Transfers", "T4", "content.md#transfers", ret="stable-id",
           actions=[accept("row:transfer", "Choose", "Import: Copy", when="copy-running"),
                    accept("row:download", "Choose", "Transfer options",
                           when="downloads-listed, not download-installing"),
                    accept("row:download", "Choose", when="download-installing", effect="nothing: it has no options"),
                    event("installer-shown", PLAYING, clears_stack=True),
                    event("opener-gone", "pop",
                          effect="the last transfer ended: the list closes, and leaves the stack under an import that "
                                 "it opened, which stays to show its end; stable focus under it")]),
    layer("Transfer options", "T5", "content.md#a-download", ret="opener",
          actions=[accept("entry:Pause", "Choose", "pop", when="download-pausable", effect="pause the transfer"),
                   accept("entry:Resume", "Choose", "pop", when="download-paused",
                          effect="the transfer goes on once it has its turn"),
                   accept("entry:Continue", "Choose", "pop", when="download-needs-player, not recipe-connected",
                          effect="the transfer goes on once it has its turn"),
                   accept("entry:Continue", "Choose", "Recipe", when="download-needs-player, recipe-connected",
                          closes_layers=True),
                   accept("entry:Try again", "Choose", "pop", when="download-failed",
                          effect="the transfer goes on once it has its turn"),
                   accept("entry:Answer", "Choose", "Open installer", when="download-asks"),
                   accept("entry:Open", "Choose", "Open installer", when="download-not-installed"),
                   accept("entry:Resume", "Choose", PLAYING, when="download-open, not download-paused", clears_stack=True),
                   accept("entry:Remove", "Choose", "Remove transfer", when="download-received"),
                   accept("entry:Remove", "Choose", "pop", when="not download-received, not download-open",
                          effect="remove the transfer"),
                   OPENER_GONE]),
    dialog("Remove transfer", "content.md#a-download",
           accept("button:Remove", "Remove", "pop-to:Transfers", effect="remove the transfer and what it received"),
           OPENER_GONE),
    dialog("Open installer", "content.md#a-game-that-asks-questions",
           accept("button:Install", "Install", "pop-to:Transfers",
                  effect="close the open game, then start the installer, which comes to the front with its window"),
           event("drive-removed", "pop", when="read-drive", effect="the installer cannot start without its drive"),
           OPENER_GONE),
    import_state("No drive", HELP, event("drive-present", "Import: Reading"),
                 event("several-drives", "Import: Several drives")),
    import_state("Reading", event("scan-found", "Import: Choose"), event("scan-empty", "Import: Nothing found"),
                 event("scan-unreadable", "Import: Unreadable"), DRIVE_REMOVED, fresh="none"),
    import_state("Unreadable", HELP, DRIVE_REMOVED),
    import_state("Nothing found", HELP, DRIVE_REMOVED),
    import_state("Several drives", accept("row:drive", "Choose", "Import: Reading"),
                 event("drive-removed", when="several-drives", effect="the list updates, stable focus"),
                 event("drive-removed", "Import: Reading", when="not several-drives",
                       effect="the drive left is read"),
                 fresh="first"),
    import_state("Choose",
                 accept("button:Import <k> games", "Import <k> games", "Import: Copy",
                        when="games-found, selection-fits, not nothing-selected"),
                 accept("button:Import <k> games", "Import <k> games", when="games-found, not selection-fits",
                        effect="greyed: notice Not enough space for these games"),
                 accept("button:Import <k> games", "Import <k> games",
                        when="games-found, selection-fits, nothing-selected",
                        effect="greyed: notice Include a game to import it"),
                 accept(MANAGE_STORAGE, "Choose", "Storage games", when=MANAGE_WHEN),
                 *toggle("Include", "Exclude", effect="include or exclude the game"),
                 press("option", "Choose its game", "Game of a find", on="row:toggle", when="destinations-offered"),
                 accept("row:recipe", "Choose", "Recipe", when="recipes-found"),
                 DRIVE_REMOVED, step=1),
    page("Game of a find", "content.md#which-game-it-is-for",
         accept("row:game", "Choose", "pop", effect="the find goes into this game, or is a new one"),
         OPENER_GONE, template="T4", fresh="current-value"),
    import_state("Copy", accept("button:Stop importing", "Stop importing", "Stop importing"),
                 event("copy-done", "Import: Done",
                       effect="home's focus goes to the first game imported, for when the import closes; so do the other "
                              "ends of a copy on screen"),
                 event("drive-removed", "Import: Drive removed", when="read-drive"),
                 event("storage-full", "Import: Storage full"),
                 step=2),
    import_state("Done", FINISH, *text_page_keys(when="long-list"), step=3, back_hint="OK"),
    import_state("Drive removed", FINISH,
                 event("drive-present", "Import: Choose",
                       effect="the drive is read again; the games imported are marked Already on the console"),
                 back_hint="OK"),
    import_state("Storage full", accept(MANAGE_STORAGE, "Choose", "Storage games", when=MANAGE_WHEN), FINISH,
                 event("drive-removed", "Import: Drive removed", when="read-drive"),
                 event("space-freed", "Import: Choose", when="read-drive-mounted", on_return=True,
                       effect="return-time: Manage storage closes and the games not imported fit; Choose shows them "
                              "selected"),
                 fresh="first", back_hint="OK"),
    dialog("Stop importing", "content.md#import",
           accept("button:Stop", "Stop", "Import: Done", closes_layers=True,
                  effect="discard the game being copied; Done replaces Copy")),
    screen("Recipe", "T4", RECIPE_SPEC, "primary-action", "opener",
           actions=[accept("button:Install", "Install", when="recipe-installable, not program-known",
                           effect="ask for the program"),
                    accept("button:Install", "Install", "Replace program", when="recipe-installable, program-known"),
                    accept("button:Install", "Install", when="not recipe-installable",
                           effect="greyed: notice with the reason that shows under it"),
                    accept("row:file", "Choose", "Recipe file", when="files-asked, supplies-offered"),
                    accept("row:file", "Choose", when="files-asked, not supplies-offered",
                           effect="notice There is no such file on the USB drive or the console"),
                    event("program-asked", "pop", effect="the program is in the list of transfers"),
                    event("drive-removed", "pop", when="read-drive, not import-on-stack",
                          effect="the drive it reads is gone; notice USB drive removed"),
                    OPENER_GONE]),
    page("Recipe file", RECIPE_SPEC, accept("row:supply", "Choose", "pop", effect="the program will have this file"),
         OPENER_GONE, template="T4", fresh="current-value"),
    dialog("Replace program", RECIPE_SPEC, accept("button:Install", "Install", "pop", effect="ask for the program"),
           OPENER_GONE),
    page("Import help", "content.md#import-help", template="T4", fresh="none", phase=[SHELL, FIRST_BOOT]),
]


def first_boot_step(name, step, fresh, *actions, ret="opener", back="previous-step", **kw):
    return Node("First boot: " + name, "step", "T4", "lifecycle.md#first-boot", fresh, ret, back=back,
                phase=FIRST_BOOT, flow="First boot", step=step, actions=list(actions), **kw)


def controller_check():
    """A on the first boot's controller step. A from any controller marks that controller's row and focuses it;
    the step advances only when the focused row responds and belongs to the controller that pressed A."""
    mark = "the row of the controller that pressed A shows Responds and takes focus"
    return [accept("row:controller", "Check", when="not focused-row-confirmed", effect=mark),
            accept("row:controller", "Next", when="focused-row-confirmed, not presser-focused", effect=mark),
            accept("row:controller", "Next", "First boot: Date and time",
                   when="focused-row-confirmed, presser-focused")]


FIRST_BOOT_FLOW = [
    first_boot_step("Language", 1, "current-value",
                    accept("row:language", "Choose", "First boot: Controller"), *language_jump(),
                    ret="current-value", back="none",
                    back_reason="The first step of the flow: no previous step exists."),
    first_boot_step("Controller", 2, "first", *controller_check()),
    first_boot_step("Date and time", 3, "first",
                    accept("row:Time zone", "Choose", "Time zone: regions"),
                    accept("row:field", "Edit", "Editing (date/time field)", when="not network-time"),
                    accept("row:field", "Edit", when="network-time", effect=NETWORK_SETS_CLOCK),
                    press("left-right", "Adjust", on="row:Time format", effect="cycle 24-hour, 12-hour"),
                    accept("button:Next", "Next", "First boot: Interface size")),
    first_boot_step("Interface size", 4, "current-value",
                    accept("row:size", "Choose", "First boot: Your profile", effect="apply the size"),
                    ret="current-value"),
    first_boot_step("Your profile", 5, "primary-action",
                    accept("row:Name", "Choose", "Text entry"), accept("row:Picture", "Choose", "Profile picture"),
                    accept("button:Next", "Next", "First boot: Your games")),
    first_boot_step("Your games", 6, "primary-action",
                    *import_entry("button:Import <n> games", "Import <n> games", when="drive-with-games", copying=False,
                                  clears_stack=True, effect="finish first boot"),
                    accept("button:Go to home", "Go to home", ROOT, clears_stack=True, effect="finish first boot"),
                    HELP),
]

CHARGER_NOTICE = "greyed: notice Connect the charger to install"
POWER_OFF = [*held(request("button:Power off", "Power off", "power-off")),
             event("request-refused", effect="notice The console couldn't power off")]


def installer_step(name, step, fresh, *actions, ret="opener", back="previous-step", **kw):
    return Node("Installer: " + name, "step", "T4", "lifecycle.md#installation", fresh, ret, back=back,
                phase=INSTALLER, flow="Installer", step=step, actions=list(actions), **kw)


INSTALLER_FLOW = [
    installer_step("Language", 1, "current-value",
                   accept("row:language", "Choose", "Installer: Choose", when="not no-internal-drive"),
                   accept("row:language", "Choose", "Installer: No drive", when="no-internal-drive"),
                   *language_jump(), ret="current-value",
                   back="none", back_reason="The first step of the flow: no previous step exists."),
    installer_step("Choose", 2, "first",
                   accept("button:Install", "Install", "Installer: Confirm", when="not battery-low"),
                   accept("button:Install", "Install", when="battery-low", effect=CHARGER_NOTICE),
                   accept("row:drive", "Choose", when="several-drives", effect="select the drive")),
    installer_step("No drive", 2, "primary-action", *POWER_OFF),
    dialog("Installer: Confirm", "lifecycle.md#installation",
           accept("button:Erase and install", "Erase and install", "Installer: Installing", when="not battery-low",
                  closes_layers=True),
           accept("button:Erase and install", "Erase and install", "pop", when="battery-low",
                  effect="notice Connect the charger to install"),
           phase=INSTALLER),
    installer_step("Installing", 2, "none",
                   event("install-done", "Installer: Done"), event("install-failed", "Installer: Failed"),
                   back="none", back_reason="Writing is never interrupted by a press."),
    installer_step("Done", 3, "primary-action", *POWER_OFF, back="none",
                   back_reason="The installation is complete and the only forward action is Power off, "
                               "which B must never trigger."),
    installer_step("Failed", 2, "primary-action",
                   *held(accept("button:Try again", "Try again", "Installer: Installing",
                                when="not battery-low, not chosen-drive-gone"),
                         accept("button:Try again", "Try again", "Installer: Choose",
                                when="not battery-low, chosen-drive-gone, not no-internal-drive"),
                         accept("button:Try again", "Try again", "Installer: No drive",
                                when="not battery-low, chosen-drive-gone, no-internal-drive"),
                         accept("button:Try again", "Try again", when="battery-low", effect=CHARGER_NOTICE)),
                   *POWER_OFF),
]

LATER = accept("button:Later", "Later", "flow-opener")


def update_state(name, fresh, *actions, **kw):
    return Node(f"Update ({name})", "step", "T4", "lifecycle.md#update", fresh, "opener", back="flow-opener",
                flow="Update", actions=list(actions), **kw)


UPDATE_FLOW = [
    update_state("none", "none",
                 event("update-found", "Update (found)", effect="a drive that is connected, or the network, has an update")),
    update_state("found", "primary-action",
                 accept("button:Update", "Update", "Update (applying)", when="not battery-low"),
                 accept("button:Update", "Update", when="battery-low",
                        effect="greyed: notice Connect the charger to update"),
                 LATER,
                 event("drive-removed", "Update (none)", when="read-drive, not other-update"),
                 event("drive-removed", "Update (found)", when="read-drive, other-update",
                       effect="the update of another drive"),
                 event("update-found", "Update (found)", when="read-network",
                       effect="the update of the drive that is connected"),
                 event("network-lost", "Update (none)", when="read-network"),
                 back_hint="Later"),
    update_state("applying", "none",
                 event("update-ready", "Update (ready)"),
                 event("update-stopped", "Update (stopped)", effect="a verification or write error, or a download cut short"),
                 event("drive-removed", "Update (stopped)", when="read-drive")),
    update_state("ready", "primary-action",
                 *held(request("button:Restart", "Restart", "restart", "not write-in-progress")),
                 event("request-refused", effect="notice The console couldn't restart"),
                 accept("button:Restart", "Restart", when="write-in-progress", effect=WAIT_NOTICE),
                 *held(LATER), back_hint="Later"),
    update_state("stopped", "primary-action",
                 accept("button:OK", "OK", "flow-opener"), back_hint="OK"),
]


def overlay(id, template, spec, event_name, withdrawing_event, effect, phase=None):
    """An overlay: opened by a system event, withdrawn by another, never on the stack and taking no input."""
    return Node(id, "overlay", template, spec, "none", "none", back=None, home=None, menu=None, phase=phase,
                event=event_name,
                actions=[event(withdrawing_event, effect=effect)])


SYSTEM_LAYERS = [
    layer("No-controller state", "layer", "feedback.md#no-controller", "none", "fresh", back="none", home="none",
          menu="none", phase=SETUP, event="no-controller",
          back_reason="It closes by itself when a controller or a keyboard connects.",
          home_reason="No input device exists to press HOME.",
          admits=["battery-critical", "idle", "prepare-for-sleep", "prepare-for-shutdown", "shell-start-limit"],
          actions=[event("controller-connected", "pop",
                         effect="a wired controller, one already paired or a keyboard: the place under it shows, "
                                "focus as it was"),
                   event("gamepad-found", effect="pair it without a question; the text names it"),
                   event("gamepad-answers", "pop",
                         effect="the first press of a gamepad paired here, swallowed: as controller-connected"),
                   event("pair-failed", effect="the text says so; the search goes on")]),
    overlay("Notice", "layer", "feedback.md#notice-rules", "notice", "notice-timeout", "the notice fades out", SETUP),
    overlay("Level indicator", "layer", "feedback.md#level-indicator", "level-key", "level-timeout",
            "fades out 1.5 s after the last change", SETUP),
    layer("Controller lost", "T6", "feedback.md#controller-lost-during-a-game", menu="close-all", menu_else="open",
          event="controller-lost", ends_with_game=True,
          actions=[accept("button:Continue without it", "Continue without it", PLAYING, clears_stack=True),
                   event("no-controller", "No-controller state",
                         effect="no gamepad and no keyboard remain: the no-controller state replaces the dialog"),
                   event("controller-reconnected", "pop", effect="the place under it shows, focus as it was; notice")]),
    layer("Battery critical", "T6", "feedback.md#critical-battery", "safe-choice", menu="close-all", menu_else="open",
          phase=SETUP, event="battery-critical", back_hint="Cancel",
          actions=[*held(request("button:Sleep", "Sleep", "sleep", "sleep-available, not write-in-progress",
                                 REQUEST_SLEEP),
                         request("button:Power off", "Power off", "power-off",
                                 "not sleep-available, not write-in-progress"),
                         accept("button:Keep playing", "Keep playing", PLAYING,
                                when="game-in-front, not write-in-progress", clears_stack=True),
                         accept("button:Cancel", "Cancel", "pop", when="not game-in-front, not write-in-progress")),
                   accept("button:OK", "OK", "pop", when="write-in-progress"),
                   event("countdown-end", when="not write-in-progress",
                         effect="request sleep, or power off where sleep is unavailable"),
                   event("request-refused", effect="the matching notice; the dialog stays"),
                   event("no-controller",
                         effect="nothing: gamepads are paired, and the no-controller state opens once the dialog closes"),
                   event("controller-lost", when="game-in-front",
                         effect="nothing: the controller lost dialog opens once this one closes"),
                   event("charger-connected", "pop",
                         effect="Charging notice; the place under it shows, focus as it was")]),
    overlay("Companion", "T7", "multi-screen.md", "secondary-output", "secondary-output-gone",
            "the output is disabled or disconnected, or becomes the primary: the companion is withdrawn"),
]

NODES = [*BOOT, *HOME, *PROFILES, *SETTINGS, *IMPORT, *FIRST_BOOT_FLOW, *INSTALLER_FLOW, *UPDATE_FLOW, *SYSTEM_LAYERS]

HEADER = [
    "# Navigation graph of Hearth: every screen, step and layer. Model: navigation.md.",
    "# Schema and invariants: navigation.md#navigation-graph.",
    "# Generated by tools/navigation/gen.py: edit it, not this file.",
]


def value(v):
    if v is True:
        return "true"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, list):
        return "[" + ", ".join(value(x) for x in v) + "]"
    return '"' + v.replace("\\", "\\\\").replace('"', '\\"') + '"'


def table(name, pairs):
    """A TOML table: the header, then each pair whose value is set."""
    return [name] + [f"{k} = {value(v)}" for k, v in pairs if v is not None and v is not False]


def action_lines(a):
    return table("[[node.action]]", [
        ("button", a.button), ("on", a.on), ("when", a.when), ("target", a.target), ("effect", a.effect),
        ("request", a.request), ("hint", a.hint), ("hint_in", a.hint_in), ("clears_stack", a.clears_stack),
        ("closes_layers", a.closes_layers), ("on_return", a.on_return)])


def in_shell(n):
    return n.phase is None or SHELL in n.phase


def node_lines(n):
    lines = table("[[node]]", [
        ("id", n.id), ("kind", n.kind), ("template", n.template), ("phase", n.phase), ("flow", n.flow),
        ("step", n.step), ("trigger", "event" if n.event else None), ("event", n.event), ("spec", n.spec),
        ("entry.fresh", n.fresh), ("entry.return", n.ret), ("back", n.back),
        ("back_reason", n.back_reason), ("back_hint", n.back_hint), ("back_inner", n.back_inner),
        ("home", n.home if in_shell(n) else None), ("menu", n.menu), ("menu_else", n.menu_else),
        ("home_reason", n.home_reason), ("menu_hint", n.menu_hint),
        ("editing", n.editing), ("ended_by_events", n.ended_by_events),
        ("slots", n.slots), ("ends_with_game", n.ends_with_game), ("admits", n.admits)])
    for a in n.actions:
        lines += action_lines(a)
    return lines


def render():
    meta = table("[meta]", [
        ("version", VERSION), ("root", ROOT), ("start", START), ("quick_access", QUICK_ACCESS), ("playing", PLAYING),
        ("over_game", [PLAYING, PROGRAM_KEYBOARD]), ("writes", WRITES), ("sections", SECTIONS)])
    blocks = [HEADER + [""] + meta]
    blocks += [table("[[global_event]]", [
        ("event", g.event), ("phases", g.phases), ("when", g.when), ("target", g.target), ("over", g.over),
        ("closes_layers", g.closes_layers), ("effect", g.effect)]) for g in EVENTS]
    blocks += [node_lines(n) for n in NODES]
    return "\n\n".join("\n".join(b) for b in blocks) + "\n"


def main():
    parser = argparse.ArgumentParser(description="Generate the navigation graph.")
    parser.add_argument("output", help="the TOML file to write")
    args = parser.parse_args()
    with open(args.output, "w", encoding="utf-8") as f:
        f.write(render())
    print(f"{len(NODES)} nodes, {len(EVENTS)} global events")


if __name__ == "__main__":
    main()
