"""Generate docs/design/navigation.toml, the navigation graph of docs/design/navigation.md.

The graph is declared below: the system events, then one node per screen, flow state and
layer. Edit it here, then regenerate and check:

    python3 tools/navigation/gen.py docs/design/navigation.toml
    python3 tools/navigation/check.py docs/design/navigation.toml
"""

import argparse
from dataclasses import dataclass, field

from check import VERSION

SHELL, FIRST_BOOT, INSTALLER = "shell", "first-boot", "installer"
SETUP = [SHELL, FIRST_BOOT, INSTALLER]

ROOT, START, HOME_MENU, PLAYING = "Home Recent", "Boot", "HOME menu", "Playing"
WRITES = ["Installer: Installing", "Update (applying)"]


@dataclass
class Action:
    button: str
    on: str | None = None
    when: str | None = None
    target: str | None = None
    effect: str | None = None
    hint: str = ""
    hint_in: str | None = None
    clears_stack: bool = False
    closes_layers: bool = False


@dataclass
class GlobalEvent:
    event: str
    phases: list[str]
    target: str
    when: str | None = None
    over: str = "current"
    effect: str | None = None


@dataclass
class Node:
    id: str
    kind: str
    template: str | None
    spec: str
    fresh: str
    ret: str
    back: str | None = "pop"
    home: str | None = "menu"
    phase: str | list[str] | None = None
    flow: str | None = None
    step: int | None = None
    event: str | None = None
    back_reason: str | None = None
    back_hint: str | None = None
    back_inner: str | None = None
    home_else: str | None = None
    home_reason: str | None = None
    home_hint: str | None = None
    editing: bool = False
    note: str | None = None
    actions: list[Action] = field(default_factory=list)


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


def dialog(id, spec, *actions, **kw):
    """A T6 dialog that focuses its safe choice and closes with Cancel or B."""
    kw.setdefault("back_hint", "Cancel")
    cancel = accept("button:Cancel", "Cancel", "pop")
    return layer(id, "T6", spec, "safe-choice", actions=[*actions, cancel], **kw)


def toggle(on_hint, off_hint, **kw):
    """The two actions of a toggle row: each names the effect A has."""
    return [accept("row:toggle", on_hint, when="not toggled-on", **kw),
            accept("row:toggle", off_hint, when="toggled-on", **kw)]


def text_page_keys(**kw):
    return [press("up-down", "", effect="scroll by line", **kw),
            press("L2", "Page", effect="previous page", **kw), press("R2", "Page", effect="next page", **kw)]


def letter_jump(**kw):
    return [press("L2", "", effect="previous letter", **kw), press("R2", "", effect="next letter", **kw)]


def language_jump():
    """The language list jumps by letter only when it is longer than one screen."""
    return letter_jump(when="long-list")


EVENTS = [
    GlobalEvent("power-key-short", SETUP, "Asleep", "sleep-available, not write-in-progress", "home-menu-if-playing",
                "close the layers over the screen first; over a game, the HOME menu opens and the game pauses"),
    GlobalEvent("power-key-short", SETUP, "Power menu", "not sleep-available, not write-in-progress", "home-menu-if-playing"),
    GlobalEvent("power-key-short", SETUP, "Notice", "write-in-progress",
                effect="the notice Wait until <operation> finishes; nothing else"),
    GlobalEvent("idle", SETUP, "Idle", "not playing"),
    GlobalEvent("no-controller", SETUP, "No-controller state", over="home-menu-if-playing",
                effect="never within 5 s of the shell's first frame or of waking"),
    GlobalEvent("controller-lost", [SHELL], "Controller lost", "playing", "home-menu-if-playing"),
    GlobalEvent("battery-critical", SETUP, "Battery critical", over="home-menu-if-playing"),
    GlobalEvent("display-disconnected", [SHELL], HOME_MENU, "playing",
                effect="a display the game uses disconnects: the game pauses; notice Display disconnected"),
    GlobalEvent("drive-removed", [SHELL], "Notice",
                effect="an import or update state that shows the drive also follows its own event:drive-removed action"),
    GlobalEvent("update-ready", [SHELL], "Notice", "not update-stage-shown",
                effect="Settings > System > System update shows Ready with its Restart row"),
    GlobalEvent("update-stopped", [SHELL], "Notice", "not update-stage-shown",
                effect="Settings > System > System update shows the status line Update stopped"),
    GlobalEvent("notice", SETUP, "Notice", effect="any other event that has a notice"),
    GlobalEvent("level-key", SETUP, "Level indicator", "not home-menu-open"),
    GlobalEvent("secondary-output", [SHELL], "Companion"),
    GlobalEvent("new-display", [SHELL], "New display", "not playing",
                effect="during play, deferred to the next time home or the HOME menu appears"),
]

FIRST_BOOT_RESUMED = ["Controller", "Date and time", "Interface size", "Your games"]

BOOT = [
    screen("Boot", "boot", "lifecycle.md#boot", "none", "none", back="none", home="none", phase="boot",
           event="power on or restart",
           back_reason="No shell is on screen; presses are not queued.",
           home_reason="No shell is on screen to draw the HOME menu.",
           actions=[event("first-screen-ready", ROOT), event("no-first-boot-record", "First boot: Language"),
                    event("first-boot-after-usb-install", "First boot: Controller",
                          effect="the installer chose the language"),
                    *(event("first-boot-incomplete", f"First boot: {step}",
                            effect="resume at the first step not completed")
                      for step in FIRST_BOOT_RESUMED),
                    event("removable-boot", "Installer: Language"), event("restart-limit", "Failure"),
                    event("no-session", "No session")]),
    screen("No session", "plymouth", "lifecycle.md#unrecoverable-failure", "none", "none", back="none", home="none",
           phase="failure", event="no session can run",
           back_reason="Only the power key is read.", home_reason="No program that reads a controller runs."),
    screen("Failure", "recovery", "lifecycle.md#unrecoverable-failure", ret="opener", back="none", home="none",
           phase="failure", event="shell start limit reached",
           back_reason="The recovery client has no previous place.", home_reason="The recovery client has no HOME menu.",
           actions=[accept("row:Restart", "Choose", "Shutting down"),
                    accept("row:Factory reset", "Choose", "Failure (confirm)")]),
    Node("Failure (confirm)", "layer", "recovery", "lifecycle.md#unrecoverable-failure", "safe-choice", "none",
         home="none", phase="failure", back_hint="Cancel", home_reason="The recovery client has no HOME menu.",
         actions=[accept("button:Erase", "Erase", "Shutting down", effect="request factory reset"),
                  accept("button:Cancel", "Cancel", "pop")]),
    screen("Shutting down", "boot", "lifecycle.md#power-off-and-restart", "none", "none", back="none", home="none",
           phase="shutdown",
           back_reason="No effect once the sequence has started.",
           home_reason="No shell is on screen to draw the HOME menu.",
           actions=[event("restart", START)]),
]

GAME_ACTIONS = [
    accept("game:not-suspended", "Play", "Launching"),
    accept("game:suspended", "Resume", PLAYING),
    accept("game:other-while-suspended", "Play", "Confirm (switch)"),
    press("option", "Options", "Game options", on="game"),
]
LAUNCH_FAILED = event("game-failed", "pop", effect="return to the screen that launched the game, tile focused; notice")

HOME = [
    screen(ROOT, "T1", "experience.md#home", ret="opener", back="none",
           back_reason="The root of the stack: nothing to go back to. Boundary feedback plays.",
           back_inner="From the system row, B moves focus to the recent row, with the hint Back.",
           actions=[*GAME_ACTIONS,
                    accept("tile:Library", "Open", "Home Library"),
                    accept("button:Library", "Open", "Home Library"),
                    accept("button:Import", "Import", "Import: No drive", when="not copy-running"),
                    accept("button:Import", "Import", "Import: Copy", when="copy-running"),
                    accept("button:Settings", "Open", "Settings")]),
    screen("Home Library", "T2", "experience.md#library", ret="opener",
           actions=[*GAME_ACTIONS,
                    press("Y", "Sort and filter", "Sort and filter", hint_in="header"),
                    press("L1", "", effect="previous tab; focus on its first tile", hint_in="header"),
                    press("R1", "", effect="next tab; focus on its first tile", hint_in="header"),
                    press("L2", "", effect="previous letter, or page when the sort is not by name"),
                    press("R2", "", effect="next letter, or page when the sort is not by name"),
                    accept("button:How to prepare the drive", "Open", "Import help")]),
    layer("Game options", "T5", "content.md#game-options", ret="opener", back_hint="Close",
          actions=[accept("entry:Resume", "Choose", PLAYING, closes_layers=True),
                   accept("entry:Play", "Choose", "Launching", closes_layers=True),
                   accept("entry:Play-while-suspended", "Choose", "Confirm (switch)"),
                   *toggle("Add to favourites", "Remove from favourites", effect="switch Favourite; the panel stays"),
                   accept("entry:Game details", "Choose", "Game details"),
                   accept("entry:Close game", "Choose", "Confirm (close)"),
                   accept("entry:Remove game", "Choose", "Remove game"),
                   press("option", "", "pop")]),
    layer("Sort and filter", "T5", "content.md#sort-and-filter", back_hint="Close",
          actions=[accept("row", "Choose", effect="set the sort or the platform; applied at once"),
                   *toggle("Turn on", "Turn off", effect="switch the Never played filter; applied at once"),
                   press("Y", "", "pop")]),
    screen("Game details", "T3", "content.md#game-details", ret="opener",
           actions=[accept("row:Remove game", "Choose", "Remove game")]),
    dialog("Remove game", "content.md#remove-a-game",
           accept("button:Remove", "Remove", "pop-to:Home Recent|Home Library|Storage games|Storage games (import)",
                  effect="delete the game; the layers and pages above the grid, row or list close; stable focus")),
    dialog("Confirm (switch)", "experience.md#switch-games",
           accept("button:Close and play", "Close and play", "Launching", closes_layers=True,
                  effect="stop the suspended game, then start; the spinner shows on the tile under the layers")),
    dialog("Confirm (close)", "experience.md#close-a-game",
           accept("button:Close", "Close", "menu-underlay-or-home", effect="stop the game"),
           home="close-all", home_else="menu"),
    screen("Launching", None, "experience.md#start-a-game", "fixed:launched-tile", "fresh", back="none",
           home="deferred",
           back_reason="A stray press must not cancel a quick launch, which takes under a second.",
           home_reason="HOME acts once the game maps or the launch ends.",
           actions=[event("game-mapped", PLAYING, clears_stack=True,
                          effect="if HOME was pressed, the HOME menu opens over Playing"),
                    event("one-second", "Launching (spinner)"),
                    LAUNCH_FAILED]),
    screen("Launching (spinner)", None, "experience.md#start-a-game", "fixed:launched-tile", "fresh",
           back_hint="Cancel",
           actions=[event("game-mapped", PLAYING, clears_stack=True), LAUNCH_FAILED]),
    screen(PLAYING, "none", "experience.md#states-and-transitions", "none", "fresh", back="none",
           back_reason="The game receives B.",
           actions=[event("game-exited", ROOT, clears_stack=True, effect="notice")]),
    layer(HOME_MENU, "T5", "experience.md#the-home-menu", "fixed:resume-or-volume", "opener", home="close",
          phase=SETUP, back_hint="Close",
          actions=[accept("entry:Resume", "Choose", PLAYING, when="game-open", closes_layers=True),
                   accept("entry:Home", "Choose", ROOT, when="not first-boot, not installer, not home-recent",
                          clears_stack=True, effect="clear the stack to Home; an open game stays suspended"),
                   accept("entry:Close game", "Choose", "Confirm (close)", when="game-open"),
                   accept("entry:Power", "Choose", "Power menu", when="not write-in-progress"),
                   press("left-right", "Adjust", on="row:Screen layout", when="two-screen-game",
                         effect="cycle the layouts of the two-screen game, including which screen shows"),
                   press("left-right", "Adjust", on="row:Volume", effect="change the volume in 5 % steps"),
                   press("left-right", "Adjust", on="row:Brightness", when="backlight",
                         effect="change the brightness in 5 % steps"),
                   event("game-mapped", when="launching",
                         effect="the menu stays open over Playing and gains the game's entries; focus unchanged")]),
    layer("Power menu", "T6", "lifecycle.md#power-menu", home="close-all", home_else="menu", phase=SETUP,
          actions=[accept("row:Sleep", "Choose", "Asleep", when="sleep-available", closes_layers=True),
                   accept("row:Restart", "Choose", "Shutting down"),
                   accept("row:Power off", "Choose", "Shutting down")]),
    screen("Asleep", "none", "lifecycle.md#sleep-and-wake", "none", "fresh", back="none", home="none",
           event="power key, Sleep in the power menu or the critical battery dialog, the countdown or the sleep timer",
           back_reason="Any input wakes the console and is swallowed.",
           home_reason="Any input wakes the console and is swallowed.",
           actions=[event("wake", "pop",
                          effect="show the screen that was there; over a paused game, the HOME menu with Resume "
                                 "focused; after a launch that sleep stopped, the screen that launched it, tile focused")]),
    screen("Idle", "none", "lifecycle.md#idle", "none", "fresh", back="none", home="none", phase=SETUP, event="idle",
           back_reason="Any input restores the screen and is swallowed.",
           home_reason="Any input restores the screen and is swallowed.",
           actions=[event("input", "pop", effect="show the screen that was there"),
                    event("sleep-timer", "Asleep", when="sleep-available, not write-in-progress")]),
]

SETTINGS_ROWS = [
    ("Controller", "Controller page"), ("Button layout", "Button layout"),
    ("Change player order", "Change player order"), ("Pair a controller", "Pairing"),
    ("Pair headphones", "Pairing"), ("Headphones", "Headphones page"),
    ("Screen arrangement", "Screen arrangement"),
    ("How to prepare a USB drive", "Import help"),
    ("Games", "Storage games"), ("Saves without a game", "Storage saves"),
    ("Language", "Language page"), ("Time zone", "Time zone: regions"), ("Date and time", "Date and time page"),
    ("System update", "Update page"), ("About", "About"), ("Factory reset", "Factory reset (explain)"),
]
FORGET = accept("row:Forget this device", "Choose", "Forget device")


def page(id, spec, *actions, template="T3", fresh="first", ret="stable-id", **kw):
    return screen(id, template, spec, fresh, ret, actions=list(actions), **kw)


def single_choice(id, spec, on, effect, *actions):
    """A single-choice page: it opens and returns on the current value; A applies it and returns."""
    return page(id, spec, accept(on, "Choose", "pop", effect=effect), *actions,
                fresh="current-value", ret="current-value")


SETTINGS = [
    screen("Settings", "T3", "content.md#settings",
           back_inner="From the content column, B moves focus to the navigation column; "
                      "B from the navigation column leaves Settings.",
           actions=[accept("row:section", "Choose", effect="enter the content column, as right does"),
                    *(accept(f"row:{row}", "Choose", target) for row, target in SETTINGS_ROWS),
                    accept("row:Import games", "Choose", "Import: No drive", when="not copy-running"),
                    accept("row:Import games", "Choose", "Import: Copy", when="copy-running"),
                    press("left-right", "Adjust", on="row:value", effect="change the value of the focused row"),
                    *toggle("Turn on", "Turn off", effect="switch the setting")]),
    page("Controller page", "content.md#controller-page",
         accept("row:Test buttons", "Choose", "Controller test"), FORGET, ret="opener"),
    page("Controller test", "content.md#controller-test",
         event("controller-disconnected", "pop-to:Settings",
               effect="the controller page closes too; the Controllers section shows, stable focus; notice"),
         fresh="none", ret="fresh", home_hint="HOME Menu",
         note="B may be the broken button on this page, so HOME is hinted as the second way out."),
    page("Headphones page", "content.md#headphones-page", FORGET, ret="opener"),
    dialog("Forget device", "content.md#forget-a-device",
           accept("button:Forget", "Forget", "pop-to:Settings",
                  effect="forget the device; the dialog and the device page close; stable focus")),
    page("Button layout", "content.md#button-layout", fresh="none", ret="fresh"),
    page("Change player order", "content.md#change-player-order",
         press("A", "Assign", effect="the controller that pressed A takes the next player number"),
         event("all-assigned", "pop", effect="the new order applies; the Change player order row is focused"),
         template="T4", fresh="none", ret="fresh"),
    page("Pairing", "feedback.md#bluetooth-pairing",
         accept("row:device-with-display", "Choose", "Pairing (confirm)"),
         accept("row:keyboard", "Choose", "Pairing (passkey)"),
         accept("row:gamepad", "Choose", effect="pair, trust and connect"),
         event("paired", "pop",
               effect="the page that opened pairing returns with the new device's row as its stored focus (stable-id)"),
         template="T4", ret="opener"),
    dialog("Pairing (confirm)", "feedback.md#bluetooth-pairing", accept("button:Pair", "Pair", "pop", effect="pair")),
    dialog("Pairing (passkey)", "feedback.md#bluetooth-pairing",
           event("paired", "pop", effect="the dialog closes; Pairing then returns as on its own success")),
    single_choice("Screen arrangement", "multi-screen.md#arrangement", "row:output", "make the output primary"),
    page("Storage games", "content.md#storage", accept("row:game", "Choose", "Remove game"), ret="opener"),
    page("Storage saves", "content.md#storage", accept("row:save", "Choose", "Delete save"), ret="opener"),
    dialog("Delete save", "content.md#storage", accept("button:Delete", "Delete", "pop", effect="delete the save")),
    single_choice("Language page", "content.md#language-and-region", "row:language", "apply the language",
                  *language_jump()),
    page("Time zone: regions", "content.md#language-and-region",
         accept("row:region", "Choose", "Time zone: cities"), fresh="current-value", ret="opener"),
    page("Time zone: cities", "content.md#language-and-region",
         accept("row:city", "Choose", "pop-to:Settings",
                effect="apply the zone; the region list closes too and the Time zone row is focused"),
         *letter_jump(), fresh="current-value", ret="current-value"),
    page("Date and time page", "content.md#language-and-region",
         accept("row:field", "Edit", "Editing (date/time field)")),
    layer("Editing (date/time field)", None, "lifecycle.md#first-boot", ret="none", home="replace",
          phase=[SHELL, FIRST_BOOT], back_hint="Cancel", editing=True,
          back_inner="B restores the value from before editing, then closes.",
          actions=[press("up-down", "Adjust", effect="change the edited field, with navigation repeat"),
                   press("left-right", "", effect="move to the previous or next field"),
                   press("A", "Keep", "pop", effect="write the value through timedated")]),
    page("Update page", "lifecycle.md#update",
         accept("row:Install version", "Choose", "Update (found)"),
         accept("row:Restart", "Choose", "Update (ready)"), ret="opener"),
    page("About", "content.md#about",
         accept("row:Legal notices", "Choose", "Legal notices"),
         accept("row:Open-source licences", "Choose", "Licences"), ret="opener"),
    page("Legal notices", "content.md#about", *text_page_keys(), fresh="none", ret="fresh"),
    page("Licences", "content.md#about",
         accept("row:component", "Choose", "Licence text"), *letter_jump(), ret="opener"),
    page("Licence text", "content.md#about", *text_page_keys(), fresh="none", ret="fresh"),
    page("Factory reset (explain)", "lifecycle.md#factory-reset",
         accept("button:Erase everything", "Erase everything", "Factory reset (confirm)"),
         accept("button:Back", "Back", "pop"),
         template="T4", fresh="safe-choice", ret="opener"),
    dialog("Factory reset (confirm)", "lifecycle.md#factory-reset",
           accept("button:Erase", "Erase", "Shutting down",
                  effect="request the reset, a write in progress until it is carried out, then restart")),
]

HELP = accept("button:How to prepare the drive", "Open", "Import help")
DRIVE_REMOVED = event("drive-removed", "flow-opener", effect="notice USB drive removed")
GO_TO_LIBRARY = accept("button:Go to library", "Go to library", "Home Library", clears_stack=True)
MANAGE_STORAGE = "row:Manage storage"


def import_state(name, *actions, step=None, fresh="primary-action", ret="opener"):
    return Node("Import: " + name, "step", "T4", "content.md#import", fresh, ret, back="flow-opener",
                flow="Import", step=step, actions=list(actions))


IMPORT = [
    import_state("No drive", HELP, event("drive-present", "Import: Reading"),
                 event("several-drives", "Import: Several drives")),
    import_state("Reading", event("scan-found", "Import: Choose"), event("scan-empty", "Import: Nothing found"),
                 event("scan-unreadable", "Import: Unreadable"), DRIVE_REMOVED, fresh="none", ret="fresh"),
    import_state("Unreadable", HELP, DRIVE_REMOVED),
    import_state("Nothing found", HELP, DRIVE_REMOVED),
    import_state("Several drives", accept("row:drive", "Choose", "Import: Reading"), DRIVE_REMOVED,
                 fresh="first", ret="stable-id"),
    import_state("Choose",
                 accept("button:Import <k> games", "Import <k> games", "Import: Copy", when="selection-fits"),
                 accept("button:Import <k> games", "Import <k> games", when="not selection-fits",
                        effect="notice Not enough space for these games"),
                 accept(MANAGE_STORAGE, "Choose", "Storage games (import)", when="not selection-fits"),
                 *toggle("Include", "Exclude", effect="include or exclude the game"),
                 DRIVE_REMOVED, step=1),
    import_state("Copy", accept("button:Stop importing", "Stop importing", "Stop importing"),
                 event("stop-confirmed", "Import: Done"), event("copy-done", "Import: Done"),
                 event("drive-removed", "Import: Drive removed"), event("storage-full", "Import: Storage full"),
                 step=2),
    import_state("Done", GO_TO_LIBRARY, *text_page_keys(when="long-list"), step=3, ret="stable-id"),
    import_state("Drive removed", GO_TO_LIBRARY,
                 event("drive-present", "Import: Choose",
                       effect="the drive is read again; the games imported are marked Already on the console"),
                 ret="stable-id"),
    import_state("Storage full", accept(MANAGE_STORAGE, "Choose", "Storage games (import)"), GO_TO_LIBRARY,
                 fresh="first"),
    dialog("Stop importing", "content.md#import",
           accept("button:Stop", "Stop", "pop", effect="discard the game being copied; the import shows Done")),
    Node("Storage games (import)", "step", "T4", "content.md#storage", "first", "opener", flow="Import",
         actions=[accept("row:game", "Choose", "Remove game"), DRIVE_REMOVED]),
    screen("Import help", "T4", "content.md#import-help", "none", "fresh", phase=[SHELL, FIRST_BOOT]),
]


def first_boot_step(name, step, fresh, ret, *actions, back="previous-step", **kw):
    return Node("First boot: " + name, "step", "T4", "lifecycle.md#first-boot", fresh, ret, back=back,
                phase=FIRST_BOOT, flow="First boot", step=step, actions=list(actions), **kw)


FIRST_BOOT_FLOW = [
    first_boot_step("Language", 1, "current-value", "current-value",
                    accept("row:language", "Choose", "First boot: Controller"), *language_jump(),
                    back="none", back_reason="The root of the flow: no previous step exists."),
    first_boot_step("Controller", 2, "first", "opener",
                    accept("row:controller", "Responds", when="not focused-row-confirmed",
                           effect="the row of the controller that pressed A shows Responds"),
                    accept("row:controller", "Choose", "First boot: Date and time", when="focused-row-confirmed")),
    first_boot_step("Date and time", 3, "first", "stable-id",
                    accept("row:Time zone", "Choose", "First boot: Time zone"),
                    accept("row:field", "Edit", "Editing (date/time field)"),
                    press("left-right", "Adjust", on="row:Time format", effect="cycle 24-hour, 12-hour"),
                    accept("button:Next", "Next", "First boot: Interface size")),
    first_boot_step("Time zone", 3, "current-value", "current-value",
                    accept("row:region", "Choose", effect="show the region's cities, the current one focused"),
                    accept("row:city", "Choose", "previous-step",
                           effect="apply the zone; Date and time shows with the Time zone row focused"),
                    *letter_jump(on="row:city"),
                    back_inner="From the city list, B returns to the region list with the region focused."),
    first_boot_step("Interface size", 4, "current-value", "current-value",
                    accept("row:size", "Choose", "First boot: Your games", effect="apply the size")),
    first_boot_step("Your games", 5, "primary-action", "opener",
                    accept("button:Import <n> games", "Import <n> games", "Import: Choose", when="drive-with-games",
                           clears_stack=True, effect="finish first boot; Import opens over Home"),
                    accept("button:Go to home", "Go to home", ROOT, clears_stack=True, effect="finish first boot"),
                    HELP),
]

POWER_OFF = accept("button:Power off", "Power off", "Shutting down")


def installer_step(name, step, fresh, ret, *actions, back="previous-step", **kw):
    return Node("Installer: " + name, "step", "T4", "lifecycle.md#installation", fresh, ret, back=back,
                phase=INSTALLER, flow="Installer", step=step, actions=list(actions), **kw)


INSTALLER_FLOW = [
    installer_step("Language", 1, "current-value", "current-value",
                   accept("row:language", "Choose", "Installer: Choose", when="not no-internal-drive"),
                   accept("row:language", "Choose", "Installer: No drive", when="no-internal-drive"),
                   *language_jump(),
                   back="none", back_reason="The root of the flow: no previous step exists."),
    installer_step("Choose", 2, "first", "opener",
                   accept("button:Install", "Install", "Installer: Confirm", when="not battery-low"),
                   accept("button:Install", "Install", when="battery-low", effect="notice Connect the charger to install"),
                   accept("row:drive", "Choose", when="several-drives", effect="select the drive")),
    installer_step("No drive", 2, "primary-action", "stable-id", POWER_OFF),
    dialog("Installer: Confirm", "lifecycle.md#installation",
           accept("button:Erase and install", "Erase and install", "Installer: Installing"), phase=INSTALLER),
    installer_step("Installing", 2, "none", "fresh",
                   event("install-done", "Installer: Done"), event("install-failed", "Installer: Failed"),
                   back="none", back_reason="Writing is never interrupted by a press."),
    installer_step("Done", 3, "primary-action", "stable-id", POWER_OFF, back="none",
                   back_reason="The installation is complete and the only forward action is Power off, "
                               "which B must never trigger."),
    installer_step("Failed", 2, "primary-action", "stable-id",
                   accept("button:Try again", "Try again", "Installer: Installing"), POWER_OFF),
]

LATER = accept("button:Later", "Later", "flow-opener")


def update_state(name, fresh, ret, *actions, **kw):
    return Node(f"Update ({name})", "step", "T4", "lifecycle.md#update", fresh, ret, back="flow-opener",
                flow="Update", actions=list(actions), **kw)


UPDATE_FLOW = [
    update_state("found", "primary-action", "stable-id",
                 accept("button:Update", "Update", "Update (applying)", when="not battery-low"),
                 accept("button:Update", "Update", when="battery-low", effect="notice Connect the charger to update"),
                 LATER, DRIVE_REMOVED, back_hint="Later"),
    update_state("applying", "none", "fresh",
                 event("job-done", "Update (ready)"),
                 event("job-failed", "Update (stopped)", effect="drive removed, verification or write error")),
    update_state("ready", "primary-action", "stable-id",
                 accept("button:Restart", "Restart", "Shutting down"), LATER, back_hint="Later"),
    update_state("stopped", "primary-action", "stable-id",
                 accept("button:Close", "Close", "flow-opener"), back_hint="Close"),
]


def overlay(id, template, spec, event_name, withdrawing_event, effect, phase=None):
    """An overlay: opened by a system event, withdrawn by another, never on the stack and taking no input."""
    return Node(id, "overlay", template, spec, "none", "none", back=None, home=None, phase=phase, event=event_name,
                actions=[event(withdrawing_event, effect=effect)])


SYSTEM_LAYERS = [
    layer("No-controller state", "layer", "feedback.md#no-controller", "none", "fresh", back="none", home="none",
          phase=SETUP, event="no-controller",
          back_reason="It closes by itself when a controller or a keyboard connects.",
          home_reason="No input device exists to press HOME.",
          actions=[event("controller-connected", "pop", effect="over a game, the HOME menu stays with Resume focused")]),
    overlay("Notice", "layer", "feedback.md#notice-rules", "notice", "notice-timeout", "the notice fades out", SETUP),
    overlay("Level indicator", "layer", "feedback.md#level-indicator", "level-key", "level-timeout",
            "fades out 1.5 s after the last change", SETUP),
    layer("Controller lost", "T6", "feedback.md#controller-lost-during-a-game", home="close-all",
          event="controller-lost",
          actions=[accept("button:Continue without it", "Continue without it", PLAYING, closes_layers=True),
                   event("no-controller", "No-controller state",
                         effect="no gamepad and no keyboard remain: the no-controller state replaces the dialog"),
                   event("controller-reconnected", "pop", effect="the HOME menu stays with Resume focused; notice")]),
    layer("Battery critical", "T6", "feedback.md#critical-battery", "safe-choice", home="close-all", home_else="menu",
          phase=SETUP, event="battery-critical", back_hint="Close",
          actions=[accept("button:Sleep", "Sleep", "Asleep", when="sleep-available, not write-in-progress",
                          closes_layers=True),
                   accept("button:Power off", "Power off", "Shutting down",
                          when="not sleep-available, not write-in-progress"),
                   accept("button:Keep playing", "Keep playing", PLAYING, when="game-paused, not write-in-progress",
                          closes_layers=True),
                   accept("button:Close", "Close", "pop", when="not game-paused, not write-in-progress"),
                   accept("button:OK", "OK", "pop", when="write-in-progress"),
                   event("countdown-end", "Asleep", when="sleep-available, not write-in-progress",
                         closes_layers=True),
                   event("countdown-end", "Shutting down", when="not sleep-available, not write-in-progress"),
                   event("charger-connected", "pop",
                         effect="Charging notice; over a game, the HOME menu stays with Resume focused")]),
    layer("New display", "T6", "feedback.md#new-display-dialog", home="close-all", home_else="menu",
          event="new-display", back_hint="Close",
          actions=[accept("button:Keep this display", "Keep this display", "pop"),
                   accept("button:Use the new display", "Use the new display", "pop",
                          effect="make the new output primary")]),
    overlay("Companion", "T7", "multi-screen.md", "secondary-output", "output-disconnected",
            "the companion's toplevel is destroyed"),
]

NODES = [*BOOT, *HOME, *SETTINGS, *IMPORT, *FIRST_BOOT_FLOW, *INSTALLER_FLOW, *UPDATE_FLOW, *SYSTEM_LAYERS]

HEADER = [
    "# Navigation graph of Hearth: every screen, step and layer. Model: navigation.md.",
    "# Schema and invariants: navigation.md#navigation-graph. Generated by tools/navigation/gen.py: edit it, not this file.",
]


def value(v):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, int):
        return str(v)
    if isinstance(v, list):
        return "[" + ", ".join(value(x) for x in v) + "]"
    return '"' + v.replace("\\", "\\\\").replace('"', '\\"') + '"'


def table(name, pairs):
    """A TOML table: the header, then each pair whose value is set."""
    return [name] + [f"{k} = {value(v)}" for k, v in pairs if v not in (None, False)]


def action_lines(a):
    return table("[[node.action]]", [
        ("button", a.button), ("on", a.on), ("when", a.when), ("target", a.target), ("effect", a.effect),
        ("hint", a.hint), ("hint_in", a.hint_in), ("clears_stack", a.clears_stack),
        ("closes_layers", a.closes_layers)])


def node_lines(n):
    lines = [f"# {n.note}"] if n.note else []
    lines += table("[[node]]", [
        ("id", n.id), ("kind", n.kind), ("template", n.template), ("phase", n.phase), ("flow", n.flow),
        ("step", n.step), ("trigger", "event" if n.event else None), ("event", n.event), ("spec", n.spec),
        ("entry.fresh", n.fresh), ("entry.return", n.ret), ("back", n.back), ("back_reason", n.back_reason),
        ("back_hint", n.back_hint), ("back_inner", n.back_inner), ("home", n.home), ("home_else", n.home_else),
        ("home_reason", n.home_reason), ("home_hint", n.home_hint), ("editing", n.editing)])
    for a in n.actions:
        lines += action_lines(a)
    return lines


def render():
    meta = table("[meta]", [
        ("version", VERSION), ("root", ROOT), ("start", START), ("home_menu", HOME_MENU), ("playing", PLAYING),
        ("home_hint_node", next(n.id for n in NODES if n.home_hint)), ("writes", WRITES),
        ("back_exceptions", [n.id for n in NODES if n.back == "none"]),
        ("home_exceptions", [n.id for n in NODES if n.home in ("none", "deferred")])])
    blocks = [HEADER + [""] + meta]
    blocks += [table("[[global_event]]", [
        ("event", g.event), ("phases", g.phases), ("when", g.when), ("target", g.target), ("over", g.over),
        ("effect", g.effect)]) for g in EVENTS]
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
