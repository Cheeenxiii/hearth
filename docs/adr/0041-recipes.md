# 0041: Recipes: native games, apps and player engines

Status: accepted (2026-12-23), amended (2026-12-23: [what makes a program part of the console](#part-of-the-console), [a catalogue by the project owner](#a-catalogue-by-the-project-owner), [apps](#apps), [the drives an app reads](#the-drives-an-app-reads), [what the image offers](#the-engine-hearth-native), [no legal opinion awaited](#what-changes-in-other-records)), also by [0044](0044-confirm-follows-the-controller.md) (the button that confirms), [0051](0051-one-place-to-add-games-and-apps.md) (the page of recipes and their transfers), [0052](0052-hearths-own-apps.md) (Hearth's own apps, the search for updates) and [0053](0053-catalogues-for-every-player.md) (only engines need developer mode). Extended by [0058](0058-home-by-touch.md) (`touch`, for an app used by finger alone). Amends [0011](0011-input-focus-in-the-compositor.md), [0012](0012-shell-protocol-input-and-outputs.md), [0020](0020-offline-first-and-player-engines.md), [0029](0029-player-profiles.md), [0031](0031-games-of-several-files.md), [0034](0034-button-layouts-of-games.md), [0035](0035-on-screen-keyboard.md) and [0038](0038-home-goes-home.md), and extends [0037](0037-the-engine-for-windows-games.md) to native programs; the changes are listed at the end of the decision. Amended by [0046](0046-saves-and-profiles-across-consoles.md): the key `[saves]`, for what a game keeps on one console only, and what sync leaves out. Amended by [0062](0062-music-behind-a-game.md): an app that plays music goes on behind a game. Amended by [0070](0070-one-home-of-paired-devices.md): Hearth's own apps share the sign-in to a media server.

## Context
Some programs worth having on a console are neither a file for an engine nor a Windows game:
- **native games**: a community rebuilt the engine of one game, or the game itself, as a Linux program. It usually comes without the game's data, which it takes from a copy the player owns;
- **apps** for the living room, such as a client for the player's own media server. They have no game file and need the network.

[0020](0020-offline-first-and-player-engines.md) lets the player bring an engine as a `.hearth-engine` archive from a USB drive. That does not fit them:
- they have no content to be started with: the program is the game or the app, and belongs on home with its title and picture;
- someone has to repackage each release, so redistribute it, at each version. This is true of engines too;
- their data must be put in place, sometimes prepared, before the first start;
- they come set for a desktop: a launcher, a file dialog, menus for a mouse.

Trials outside the repository ran the published Linux builds of four such programs under an unprivileged account, in a container without a GPU or a controller, without a network, with their home directory an overlay mounted without privileges:

| Tried | Result |
|---|---|
| Unpacking an AppImage without running it (three programs) | Works, with `unsquashfs` from the offset where the ELF file ends |
| A game whose data file was only placed in its home directory, in a lower layer | Its opening picture, full screen, with no option given |
| A game that prepares its data, given a file that is not the game | Refused from the command line, with status 1 and a sentence that says why |
| The same, started without data | A window whose button opens a desktop file dialog: a dead end on a console |
| A game started without its data and without its launcher | Ends at once; the names of its data files are arguments |
| An app built on a web engine | Starts and writes its settings; its picture was not seen |

Unverified: a preparation that succeeds, a controller, sound, a GPU, video, and an app on a network.

## Decision
### The recipe
A recipe says where a program is published, how to start it and which files the player must supply. It is a `.hearth-recipe` file: a ZIP archive of at most 16 MiB, 64 MiB unpacked, that holds `recipe.toml`, a cover and, if needed, a few files of its own.

```toml
format = 1                      # a larger value needs a newer Hearth
id = "example-quest"            # [a-z0-9-], 1 to 64 characters
revision = 3                    # grows with each change of the recipe
type = "game"                   # or "app", "engine"
title = "Example Quest"         # the title rules of 0018; see also "Part of the console"
version = "1.4.0"               # shown in the details
cover = "cover.png"             # optional, the checks of 0021
network = false                 # as in 0020, false by default
drives = false                  # apps only: reads the USB drives, false by default
licence = "GPL-2.0-only"        # SPDX expression, of the program
sources = "https://example.org/quest"  # where the sources of this build are
build = "official"              # or "rebuilt", "modified", with builder = "<name>"

exec = ["{program}/bin/quest", "--fullscreen", "--data", "{file:original}"]

[[download]]
url = "https://example.org/quest/1.4.0/quest-1.4.0.tar.xz"
size = 20000000                 # bytes
sha256 = "<64 hexadecimal digits>"
kind = "tar"                    # or "zip", "appimage", "file"
unpacked = 60000000             # bytes once unpacked
root = "quest-1.4.0"            # optional

[[file]]                        # optional, one for each thing the player supplies
id = "original"
label = "Your copy of Example Quest"
names = ["quest.dat"]           # or extensions = ["exa"], or folder_with = "quest.dat"

[prepare]                       # optional
exec = ["{program}/bin/quest", "--prepare", "{file:original}"]
space = 300000000               # bytes it writes, at most

[environment]                   # optional
QUEST_MENUS = "controller"
```

- **`[[download]]`.** `tar` has any compression `bsdtar` reads. `root` is the directory of the archive whose content is taken. `inner` names an AppImage inside a `zip` or `tar`, unpacked in its place. `file` is one file, written as `name`, and executable with `executable = true`. `into` puts a download in a directory of the program's, for a second one that adds data or libraries. Without it, a download goes in the program's directory itself. Downloads can share directories, but no other path: if two of them bring the same one once in place, and it is not a directory in both, the recipe is refused. Only the recipe's own files replace what a download brings. There is no kind for a distribution's package, such as a `.deb`: it usually counts on the libraries of its distribution, which the image does not have, so the program needs a build that brings them. A download that whoever built the program does not publish, such as a library or free data, has `from = "<name>"`, who publishes it, with a `licence` and `sources` of its own: all three or none. For data without sources, `sources` is its page.
- **`[[file]]`.** The player is offered the files with one of the `names`, case ignored, or one of the `extensions`, or the folders that directly hold the file `folder_with`, taken whole. `optional = true` lets the player go on without it; an argument that holds its placeholder is then left out. `place` says where a program that takes no argument looks for it, as `"home/.local/share/quest/"` or `"program/data.bin"`. A place that ends with `/` goes with `names`, and keeps the name as the recipe spells it: several `names` are alternatives, such as a full game and its demo.
- **Files of the recipe.** Those under `program/` and `home/` in the archive are laid over what is downloaded: settings that start the program full screen, with its menus for a controller and its search for updates off; a small launch script, if it needs one.
- **`{program}`, `{home}` and `{file:<id>}`** are fixed absolute paths, `/run/hearth/program`, `/run/hearth/home` and, for a file without a `place`, `/run/hearth/files/<id>`, followed by the file's extension if it has one. Programs write them in their settings, so they never change. They may be part of an argument or of a variable. The first element of each `exec` is under `{program}`.
- **`[environment]`** is given to the program only, never to the engine that starts it. It cannot set what Hearth sets (`HOME`, `LANG`, `XDG_*`, `WAYLAND_DISPLAY`, `HEARTH_*`, `APPDIR` for an AppImage, `SDL_JOYSTICK_DISABLE_UDEV`, and the variables of systemd).
- **Unknown keys are refused**, so a key added later raises `format`. Paths are relative and plain, as in 0020.
- **One recipe, one game or app.** A release that holds two games has two recipes.

A recipe can carry code, its launch script, and starts code, the program's. All of it runs in the sandbox, and none during the installation but the preparation.

### Part of the console
A recipe does more than start its program: it says how the program fits the console, so that the language, the buttons and the settings the player chose in Hearth hold in the program too. Each part below is optional.

```toml
title = { en = "Example Quest", fr = "La Quête" }

marks = "xbox"                  # the button marks the game shows: "xbox", "playstation" or "nintendo"

[[action]]
name = { en = "Jump", fr = "Sauter" }
sends = ["south"]

[[action]]
name = { en = "Open the map", fr = "Ouvrir la carte" }
sends = ["select", "start"]
at = "l3"                       # optional: the button it is on at first

[settings.language]             # the program's word for each value
other = "english"
fr = "french"

[shared]
id = "example-heroes"
title = { en = "Example Heroes", fr = "Les héros" }
place = "home/.local/share/heroes"
```

- **Text in several languages.** `title`, `label` and `name` are a string, or a table by language that has at least `en`. The shell shows the console's language, else English.
- **Actions**, for games only. They are what the page "Buttons" of the game ([0034](0034-button-layouts-of-games.md)) shows and moves, in place of a console's buttons.
  - An action has a `name` and what the game receives, `sends`: one of the twelve buttons of 0034, or two to four pressed together. Two actions never have the same `sends`. HOME is Hearth's and is never sent: a function a game has only on HOME needs another way in, set by the recipe's own files.
  - Each of the twelve buttons that no action sends alone is an action too, named by its mark. So nothing the game reads is ever out of the list.
  - An action that sends one button starts on that button, unless `at` names another. One that sends several starts on no button, unless it has an `at`. Two actions with the same `at` are refused. An action whose button is taken by the `at` of another starts on none, and a button left without an action does nothing.
  - The player puts any action on any button. It trades places with the action that was there; when it was on no button, the one it replaces is then on none.
  - "Matching labels" exists when the recipe gives `marks`. It starts from the original layout and applies 0034's rule to the actions that send one button and are on it: each goes to the button with the same mark, and what was there takes the place it left.
  - A layout the player made holds the `sends` of each action, not its name. After an update it is kept if the recipe has the same ones.
- **Settings.** `{language}`, `{interface_size}`, `{reduced_motion}`, `{button_labels}`, `{confirm_button}`, `{picture}`, `{surround}`, `{fill_screen}`, `{vibration}` and `{player}`, the name of the profile, are placeholders of the `exec` that starts the program, and of `[environment]`. They have the values of the settings at that time; a change during the game applies at its next start. The preparation, common to all players, cannot use them, and does not get the variables that do.
  - `[settings.<name>]` translates a setting into the program's words. It must have `other`, for a value it does not list, such as one a later Hearth adds. Without a table the value is Hearth's own: a language code such as `fr`, or the values of the [engine manifest](../../protocols/engine-manifest.md). `LANG` is always the console's locale.
  - `{interface_size}` is `standard`, `large` or `larger`, which Hearth draws at 1, 1.15 and 1.3 times. A program that takes a factor gets it from its table. `{reduced_motion}` is `true` or `false`.
  - `{button_labels}` is what the buttons of the controller last used are marked with: `position` when it is not known, `xbox`, `playstation` or `nintendo`, the values of [0012](0012-shell-protocol-input-and-outputs.md). It is for apps, which are also told when it [changes](#what-an-app-can-be-told). A game is refused it: its marks are those of `marks`, on which "Matching labels" rests.
  - `{confirm_button}` is the button the player presses to confirm, `bottom` or `right` ([0044](0044-confirm-follows-the-controller.md)). It is for the hints of apps, which are also told when it changes; an app always reads the bottom button for it. A game is refused it.
  - `{vibration}` lets a game hide its own option; the compositor applies the setting in any case ([0037](0037-the-engine-for-windows-games.md)).
  - `{player}` is text the player typed. It is put in place once, in one argument or variable, and nothing expands it again. Authors write it after an option (`--name={player}`), since an argument that starts with it, or with another setting before it, is refused, and quote it in a script. The dialog of an installation, or of an update that adds it, says that the program receives the player's name, and whether it uses the network.
  - A program that reads only a settings file gets the values from the recipe's launch script, as arguments.
- **Shared data.** Several games of a series can keep something in common, such as characters that go from one to another. Recipes with the same `[shared]` `id` share one directory for each player. The engine mounts it at `place`, an empty directory that the installation makes there; a download or a file of the recipe under `place` refuses the recipe.
  - It is a save like any other: kept when the games are removed, listed on the storage page, synced with the save of the game. It is deleted from there, and not while a program that uses it is open. Two programs never write to it together, since one is open at a time. Its title is that of the recipe installed last.
  - The rule of one origin below applies: a recipe from another source, or from a drive, that names it, at its installation or by an update, joins it after the same dialog.

### Player engines
A recipe of `type = "engine"` also holds an `engine.toml`: it is the recipe of a player engine: a program that opens many games of the library. That file is the manifest of 0020 (`{content}`, `{save_dir}`, `import_dir`, `control`, declared systems). `recipe.toml` then has only `format`, `type`, `id`, which is the engine's and at most 32 characters, `revision`, `title`, equal to the engine's `name`, `version`, `licence`, `sources`, `build` and the downloads. These and the files under `program/` make `{engine_dir}`. The `exec` of `engine.toml` also takes `{language}` and `{player}`, and `[settings.language]`, with the rules above. An update replaces that directory and keeps `{engine_data}`. The `.hearth-engine` file stays, for an engine its author packs whole.

### The engine `hearth-native`
Native games and apps belong to the system `native`, run by one engine that Hearth ships and that knows none of them. It is the main process of the unit and serves [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml), as `hearth-pc` does, and shares its code for the layers, the syncs and the control.

`{home}`, which is also `HOME`, and `{program}` are two overlays mounted as in 0037. Each layer has a `home` and a `program` directory; the first is on top:

| Layer | Holds | Written by |
|---|---|---|
| `{save_dir}` | what the program writes, for each player | the program |
| `setup/` | what the preparation wrote | the preparation only |
| `files/` | the player's files that have a `place` | the shell only |
| `content/` | the downloads and the files of the recipe | the installation only |

So a program that mixes its data, its settings and its saves in one directory, or that writes beside itself, needs no option for it, and each player has their own settings, saves and sign-ins. The other files of the player are bound read-only. `XDG_CACHE_HOME` is a directory for this program and this player alone in the engine's cache, removed with either. The program sees neither the layers nor the rest of the cache, as in 0037.

- **Sandbox.** That of every game, with the socket families of 0037, which SDL needs to read controllers, in an empty network unless `network` is set.
- **Pause, saves, vibration, keyboard.** The rules of 0037: `Pause()` syncs, then the freeze is the pause; files are synced every 5 s; the player opens the on-screen keyboard from quick access, for a name, a server's address or a password. The settings of the picture reach the program only through its recipe. Windows are placed as [0032](0032-windows-games-through-proton.md) says.
- **End.** The program has ended when none of its processes is left. A first process that ends by a signal or with a status other than 0 is a crash, unless the shell asked for the stop. On SIGTERM the engine passes it on, kills what is left after 3 s, syncs and exits.
- **What the image offers** is a closed list, which the documentation of the format repeats:
  - the libraries of glibc, `libstdc++.so.6`, `libgcc_s.so.1`, `libwayland-client.so.0`, `libwayland-cursor.so.0`, `libwayland-egl.so.1`, `libxkbcommon.so.0`, `libfontconfig.so.1`, `libfreetype.so.6`, `libEGL.so.1`, `libGL.so.1`, `libOpenGL.so.0`, `libGLESv2.so.2`, `libgbm.so.1`, `libdrm.so.2`, `libvulkan.so.1`, `libpipewire-0.3.so.0`, `libva.so.2`, `libva-drm.so.2` and `libva-wayland.so.2`, with the graphics drivers behind them;
  - for the scripts of a recipe, `bash`, also as `sh`, and the commands that the packages `coreutils`, `findutils`, `grep` and `sed` of the image install;
  - the certificate authorities in `/etc/ssl/certs`, for the programs with a network;
  - fonts, found through the fontconfig files of `/etc/fonts`: `sans-serif` and `monospace`, with the fallback of fontconfig, cover the characters of every language Hearth's interface offers. No family is promised by name, and a program that shows another script brings its font.

  The image names the package of each itself, never counting on the dependency of another, and a test finds everything on the list from inside the sandbox of a game. The documentation names each file and command, so that nobody has to guess. So taking one away, or a new major version of a library, is a change someone decides, knowing that recipes break. Anything else found in the image is not promised.
- **What a program brings** is the rest. It draws on Wayland, since there is no X server, and can be used with a controller alone. It looks for controllers in `/dev/input`: one that knows them only through udev, whose database and events do not reach the sandbox, sees none and needs another build. Hearth cannot check this; the documentation of the format says so.

### Apps
An app is a program that is not a game: a film client, a media centre, a client for games played on another machine. `type = "app"` declares it, and an update cannot change the type. It has a tile, opens, pauses and closes as a game does, by the same engine and in the same sandbox. It is never presented as a game.
- **On home** it is in the recent row among the games, as a video app is on the HOME Menu of the Switch: an app just used is one button away. It takes a place by the later of its last opening by the current profile and its installation, as a game does. The 12 places, and the Library tile past them with its number, count games and apps together, so an app is always on home or in the library.
- **In the library** apps have a tab of their own, "Apps", the last one, hidden while there is none, as every empty tab is. No other tab shows one. When there are apps, the tab "All" reads "Games". The library opens on its first tab that is not empty, and the number beside its title is that of the games, or of the apps on their tab. That tab is ordered by last opening, with no sort or filter.
- **What an app does not have**: play time, favourite, buttons page, and any word about saves. The library keeps the date an app was last opened, for each profile, and no duration.
- **Its words**: "Open", "Close app", "Remove app", "App details", and "data" where a game has saves, on the storage page too. The dialog that closes a program to open another reads "To open <title>" and "Close and open" for an app. The warning of lost progress depends on the program being closed: a game has it, an app does not, wherever the console closes one.
- **"Who's watching?"** takes the place of "Who's playing?" in the same dialog, under the same rules. `{home}` is the profile's, so each one has their own sign-ins and history without the app knowing of profiles.
- **One program at a time.** Opening a game while an app is open asks to close the app, and the reverse, as between two games. HOME pauses an app, and its tile has the badge "Paused": its film or music stops, and nothing plays behind home.
- **Quick access** is the one of a game, and the app goes on under it, in view, so the volume of a film is set by ear. Its block shows the app's art and title, without play time or session. Its entries are those of a game, with "Close app".
- **`network` waits for one more thing.** A game unit can reach the microphone today, by the PipeWire socket ([engine manifest](../../protocols/engine-manifest.md#sandbox)). No recipe gets a network before that socket is limited to playback.
- **Without a network** the app says so itself. Hearth neither greys its tile nor warns.
- **Video** decoded by the GPU uses the render node the sandbox already gives. The image has the VA-API driver of AMD, in Mesa, and gains `libva` and the driver of Intel. Unverified on a GPU.

#### Dimming and sleep
A film being watched keeps the console awake. An app left on its menus, or on a paused film, does not: nobody plays it, unlike a game.
- **The app says when it plays**, with the standard Wayland protocol for this, `idle-inhibit-unstable-v1`, which the compositor offers to apps only. It knows them by the security context they connect through, whose sandbox engine is `org.hearth.app`: so it knows before the program sees any global, and still does after the shell restarts. An inhibitor counts while its surface has a picture and belongs to a window of the app in front, under quick access too, and also when another window of the app covers it. An app that never asks is put to sleep in the middle of a film, which the documentation of the format says.
- **Otherwise the idle timers run** over an app in front, under quick access too, with the settings of the player. The shell gets no input then, so it takes the activity from the compositor: `get_input_idle_notification` of `ext-idle-notify-v1` ([0012](0012-shell-protocol-input-and-outputs.md)) for the input, and `app_plays` of `hearth_shell_v1` for the inhibitors. They are two facts, since a player who changes the volume of a film still watches it. The controllers of an app do not reach the compositor either, which listens to their virtual gamepads while an app is in front (unverified until level 3).
- **The timers start anew** when an inhibitor stops counting, when an app comes to the front and when the console wakes. So a film that ends after two hours leaves the whole delay, not an instant.
- **While the screen is dimmed or off**, the compositor keeps controllers, keyboard and touch from the app. The first press only wakes the screen. An app that starts to play then, such as a trailer on its menus, does not light it.
- **A controller that turns itself off during a film**, as they do when left alone, does not stop it. While an inhibitor counts, the loss of a controller, even the last, shows a notice only. The state of [feedback.md](../design/feedback.md) opens 30 s after nothing plays any more, or at once when it was Hearth that paused the film, as a sleep does: it pauses the app, which could then never start the next episode.
- **Four hours without a press** end the effect of an inhibitor, until the next press. The compositor counts them. The Switch puts itself to sleep after four hours of media too, when its option that suspends this is off ([Nintendo](https://en-americas-support.nintendo.com/app/answers/detail/a_id/22353)). It also bounds a program that asks all the time, as some libraries do by default. "Sleep after: Never" still means never.
- **Paused by HOME**, an app changes nothing: home is in front and its timers run.

#### The drives an app reads
A film client shows the films of a USB drive as it shows those of a server. With `drives = true`, for apps only, the app reads every USB drive that the shell has mounted, under `/run/hearth/drives`, also `{drives}` in `exec` and `[environment]`.
- **`/run/media` is bound there**, where udisks2 mounts the drives (`BindReadOnlyPaths=`), when the app starts. A drive plugged in later appears in the sandbox, and one that is unplugged leaves it: the mounts of the system reach the namespace of a unit, and none goes the other way. `hearth-native` mounts its layers in that same namespace and never makes its mounts private, or drives would stop arriving. Tried in a mount namespace of an unprivileged user; unverified with systemd and udisks2. The image creates `/run/media` at each start, through `tmpfiles.d`: udisks2 only does so for the first drive, and an app opened before would not start, for want of what to bind.
- **Every mount under `/run/media` is read-only.** The bind makes so only the drives present when the app starts. One plugged in later keeps the options of its own mount, `ro,nosuid,nodev,noexec`, which the shell asks of udisks2. What writes to a drive mounts it elsewhere, as the drives for games are, in `/media` ([0057](0057-games-on-a-second-drive.md#the-drive)).
- **The app follows them by itself**: `/proc/self/mountinfo` lists the mounts, and `poll` tells when one comes or goes. Each is a directory below `{drives}`, at a depth the app does not count on. Hearth adds no message for it.
- **A drive can be unplugged at any time**, as during an import, a film being played or paused included. The app says itself that the drive is gone.
- **It sees whole drives**, not only films: Hearth cannot tell what a file is for. An app with the drives and a network can send what a drive holds. So the dialog of an installation says that the app reads the USB drives, beside whether it uses the network, and an update that adds either shows it again.
- **The notice of a drive** without games or an update, "no games found", is not shown while such an app is in front: the player plugged it in for the app. The other notices keep their rules.
- **Not for games and engines**: what they need from a drive is a `[[file]]` or a game of the library, which stays once the drive is gone. A recipe of another type that has the key is refused.

#### What an app can be told
An app can connect to the Unix socket named by `HEARTH_APP`, `/run/hearth/app.sock` in its sandbox, which `hearth-native` serves to one connection: a new one takes the place of the one before. Each message is one line of text. The app ignores those it does not know, so that a later Hearth can add some.
- **A pause coming.** A film client has a position to send before it is frozen. An app that wants to know sends the line `pause-notice` once connected. On `Pause()`, for HOME, sleep or any other cause, it gets the line `pause`, and answers `ready` when it is done. The engine syncs meanwhile, waits 1 s at most, then syncs again and returns, within the 2 s of `org.hearth.Game1`. On `Resume()` it gets `resume`. Each `pause` has its own `ready`, so a late one never answers the next pause, and anything else the app sends closes the connection. A program that did not ask is frozen as a game is, without waiting.
- **The buttons of the controller.** The app gets `button_labels <value>` when it connects and each time the value changes, with the values of `{button_labels}`, so its hints follow a player who changes controllers.
  - It gets `confirm_button <value>` in the same way, with the values of `{confirm_button}`, from the property `ConfirmButton`.
  - `org.hearth.Game1` gains the property `ButtonLabels`, a string the shell writes, with `InvalidArgs` for any other value. The shell writes it at each change, and after it takes over a game from a previous shell; while the app is frozen, only the last value, after the thaw and before `Resume()`. The socket exists before the program starts, and gives the value of the start until the shell writes another.
  - The controller is the only one connected, else the last one the shell heard. While an app has the controllers the shell hears HOME and the quick button only, and nothing links a gamepad the app reads to the controller behind it ([0023](0023-controllers-in-the-shell-protocol.md)). So with two controllers of different marks, the hints follow the other one from its next press of HOME or of the quick button, until InputPlumber can say more.
- **The keyboard.** With `keyboard = "on-request"`, for apps only, the on-screen keyboard opens when the app enables `text-input-v3`, and closes when it disables it. If the player closes the keyboard, it stays closed until the app enables it again; an enabling that only follows the return of the focus, after quick access for instance, does not count. The shell tells the compositor this key. This is a promise of the recipe's author, that the app does so only for a field the player chose. Without it the rule of [0035](0035-on-screen-keyboard.md) holds, and the player opens the keyboard from quick access.

### Installing
1. **The downloads.** For each, the shell looks on the mounted drives for a file of its `size`, whatever its name, and copies it while computing its SHA-256. If none is right, it downloads the file when the console is connected, and otherwise names the file to put on the drive. Nothing is unpacked before its SHA-256 is right.
2. **Unpacking** runs in a unit of its own that sees the archive and an empty directory, with no network, devices or display. `unsquashfs` and `bsdtar`, from the distribution, read the archives; an AppImage is never run to unpack itself. The shell measures the directory while the unit runs, every 100 ms, and stops it past `unpacked`, past 65,535 entries or when less than 512 MB is free (on a drive for games of [0057](0057-games-on-a-second-drive.md), which reserves nothing, when it is full); the reserve covers what is written between two measures. It then walks the result without following links. A device, a socket, a pipe, or a link that is absolute or leaves the directory refuses the download. Other links are kept, since AppImages have them. Files get the modes of 0020, directories 0755. The downloads are then put together, and refused if they share more than directories.
3. **The files of the recipe** pass the archive checks of 0020 and are written in a directory of their own, then moved in place one by one, beneath the program's directory and never through a link.
4. **The player's files.** For each `[[file]]` the shell shows its label and what matches on the drives, found by the scan of 0018, and among the games of the library. The player picks with the controller; nothing is typed. What comes from a drive is copied, a folder by the rules of 0031. What comes from the library is linked, or copied when it is on another file system; a link is safe because the file is only ever mounted read-only or in a lower layer.
5. **The preparation** runs `prepare.exec` through `hearth-native`, in the same sandbox without display, sound, devices, drives or network, `setup/` being its upper layer, stopped past `space` or the 512 MB reserve as an unpacking is. Status 0 is success. On any other the shell shows the last lines of its output, as text, and offers to pick other files. A line `progress <0 to 1>` in that output moves the bar. The player can stop it.
6. **The whole directory** is moved into the library in one rename, as in 0031. An installation cut short leaves only what it downloaded from the network, in `incoming/`, which can go on. That is deleted once installed, or when another installation starts.

The dialog before the first step gives the title, the size, where the recipe comes from, whether the program uses the network and, for an app, reads the USB drives, its licence, or "Several licences" when its expression names more than one, choices included, and, according to the recipe, who built it and who publishes its other parts. The details give the whole expression, and the licences of the other parts. No launcher, setup window or technical name shows after that.

- **Hearth does not interpret the player's files.** It never says which copy is the right one and checks none; the program decides. The labels, and the names that select what is offered, are the words of the recipe's author, shown as such.
- **Identity.** The id in the library is the SHA-256 of `hearth recipe 1\n` and the recipe's `id`, so it outlives versions, and the saves with it.
- **One origin.** The library's row, which outlives a removal, records the source an installed recipe came from, or that it came from a drive. Only the same source updates it without a question. A recipe from another source, or from any drive, when the same `id` is installed or has saves, is installed after a dialog that says the new program will have those saves and sign-ins, or the engine's data.

### Updates
A higher `revision` from the same origin shows as an update. It is installed beside the present version, with the player's files linked over and the preparation run again, then takes its place in one exchange (`renameat2`). The `recipe.toml` kept in the directory is what says which version is installed: `Library::open` reads it again and clears the other copy, so a crash at any step leaves one whole version. If anything fails, the present one stays. The files are matched by the `id` of their `[[file]]`: a new one that is required, or one that no longer fits its entry, is asked of the player, and the present version stays if they decline. A program that is open is not updated. Saves are not touched; whether a new version reads them is its own affair. A drive can bring back an older revision, after a confirmation.

### Sources
- **A source is a directory on a web server** with an `index.toml` and recipe files. Any static hosting does. The index holds a `format`, the source's `name` and, for each recipe, its `id`, `title`, `type`, `revision`, `file`, a path below the index, `size` and `sha256`. It is at most 1 MiB.
- **The player adds it** by typing its address, or from a `.hearth-source` file on a drive, which holds the address. The dialog shows the address and says that Hearth checks nothing of what the source offers. Sources are a field of the shell's settings. Removing one keeps what it installed, without updates.
- **Hearth ships no source and suggests none**: no default, no link in its documentation or its repositories. The page is empty until the player adds one.
- **Nothing runs by itself.** An index is read when the player opens the page, never in the background. Without a network the page shows what was read last.
- **Downloads** run `curl`, from the image, in a transient user unit that can write to one directory: `https` only, redirections included, stopped past the announced size, resumed after a cut. The requests carry no identifier and a neutral user agent; a server still sees the console's address. A source can name an address of the local network; what it answers is kept only as an index that parses or a file whose SHA-256 is right.
- **HTTPS and the SHA-256 are the whole chain.** A source that is taken over can offer a bad program, which the sandbox contains, as it contains a bad program from an honest one.

### Offline
A drive with the recipe and its downloads beside it installs everything on a console that has never had a network. The scan of 0018 lists the recipes of a drive on the same page as those of the sources, and the import of games skips them, with the files they name.

### Builds made for Hearth
Some projects publish nothing the rules above can use: a Flatpak or a distribution's package only, no Linux build, or a program that needs a change to be used with a controller. The author of a recipe may then publish a build of their own, from the project's sources as they are (`build = "rebuilt"`) or changed (`"modified"`). It is a download like any other.
- **Who publishes it answers for it**, where they host it, under the licence of the program. A copyleft licence asks for the exact sources of that build, its changes and its build scripts included: `sources` leads there, not to the original project. Other licences have terms of their own, such as saying that the program was changed, or forbidding any commercial use.
- **The player is told**: "Official version", "Built by <builder>" or "Modified by <builder>", in the dialog and in the details, under the words "According to the recipe": Hearth cannot check it.
- **`build` speaks of the program alone**: the game, app or engine that `title` names, not its launch script or the parts beside it. It is `"official"` when the project's own build is used as published. Settings, a launch script, data or a library the build lacks leave it so. A recipe that replaces code of the build, or has it load a library in place of one it brings, makes it `"modified"`, whether that comes from a download or from a file of the recipe. `builder` is then the recipe's author, and `sources` leads to the changed code too, unless it is in a part with `sources` of its own.
- **The other parts are told too**, under the same words: a sentence says who publishes them, from the names in `from`, and the details give each with its licence and sources.
- **A change is offered to the project first.** A fork is for what it does not take, and follows its versions.
- **Hearth's repository and image hold none.** What its owner publishes elsewhere is the subject of the next section.

### A catalogue by the project owner
The project owner also publishes a public catalogue of recipes, for programs that Hearth does not review. It has a repository of its own, but the same owner, and exists for Hearth: calling it separate would not change who answers for it. The owner agrees to answer for what it lists.
- **Hearth does not lead to it.** The code, the image and the documentation neither ship, name, suggest nor link to it. This record says that it exists, to be honest about it, and no more. It is a source like any other, which the player adds, without any privilege in the format or in the shell.
- **What it accepts.** Code written independently of the original game, or released by those who hold its rights. Code reconstructed by hand from the original's is neither: it needs an exception, named and justified in the catalogue itself. There is no exception to the refusals below.
- **What it refuses.** A program that needs or carries a key, a firmware or an encrypted console program, or that circumvents a protection in any other way; a recipe or a download that holds data of a commercial game, edited or not, or its code translated by a machine. It does not take recipes that name the files of a console game either, which the research [below](#what-changes-in-other-records) does not cover. The data of a game that its rights holders offer free to everyone and for good, by a public statement, may be downloaded from where they allow it and within their terms: unmodified, unless those terms allow sharing changes. Every other refusal holds for such a game too, and the research did not cover this point.
- **Builds made for Hearth** can be published with it, under the rules above and these.
- **A contested recipe** is removed quickly: the catalogue gives a contact for that.

### Developer mode
Recipes of `type = "engine"` exist only while developer mode is on, under the rules of 0020: turned off, what they installed stays on the console with its saves and is not shown. Games and apps are open to every player since [0053](0053-catalogues-for-every-player.md), which says what protects them instead.

### What changes in other records
- **0020, what Hearth provides.** The shell downloads what a recipe points to, and lists what a source chosen by the player offers. The rule that Hearth never provides, names, lists or links a runner stands for its code, its image, its documentation and its repository. It no longer covers every repository its owner runs: [the catalogue](#a-catalogue-by-the-project-owner) is the exception.
- **0020, the player's files.** Its import shows every file and says nothing of what is needed. A recipe's author can now name what is needed, and Hearth shows only what matches. Hearth itself still knows no file, and its documentation names none.
- **0020, network.** For a recipe, `network` is a property of the game or app. It is still never a switch the player manages. Its unverified points hold back the recipes that set it.
- **0020, opaque engines** (`control = "none"`) get the socket families of 0037 in the same empty network, and `SDL_JOYSTICK_DISABLE_UDEV=1`. Program runtimes open a netlink socket to watch addresses, and some end when it is refused.
- **0029.** `plays` also holds the last opening of an app by a profile, with no play time. An engine still knows nothing of profiles, but a program can be given the player's name. Beside the directories of games, `saves/<profile id>/` holds those of shared data, named by the SHA-256 of `hearth shared 1\n` and their `id`; the library keeps their titles and origins, and measures and deletes them as it does saves. The unit of a game that has some binds that directory too, which the [engine manifest](../../protocols/engine-manifest.md#sandbox) will say.
- **0034.** A recipe takes the place of `[buttons.<system>]`, with actions for buttons. What a game sees for a button can be several, so `set_game_buttons` takes an ordered list for each, in a new version of the protocol. A layout can leave an action on no button.
- **0020, the sandbox.** The unit of an app with `drives` has `/run/media` too, read-only, as the [engine manifest](../../protocols/engine-manifest.md#sandbox) says.
- **0011.** An app in front receives no input while the screen is dimmed or off.
- **0012.** `ext-idle-notify-v1` serves an app in front too, beside secondary outputs. `button_labels` is that of the only controller connected, whether it was heard or not.
- **0038.** The idle timers run under quick access when it is over an app.
- **0035.** The keyboard opens by itself for an app whose recipe says that it asks.
- **0031.** The id of a game from a recipe comes from the recipe, not from its data. `setup/` also holds a preparation. The whole of `content/` can be replaced, by an update.
- **0037.** What it changes in the protocols for `pc` applies to `native`: several Wayland connections, `wl_keyboard`, the socket families, what `Pause()` stops.
- **The legal review** behind 0020 did not consider sources, Hearth downloading a program, nor a recipe that names the player's files. Research made since (2026-12-23, kept outside the repository) found no obstacle to sources the player adds, to their downloads, nor to naming files of PC games that nothing protects. It is not a lawyer's opinion, and does not settle how the rules on links apply to a recipe. The project owner decided to seek no such opinion, as in [0022](0022-libretro-cores.md), and accepts that risk: sources, their downloads and recipes that name the player's files ship in Hearth without waiting for one, and so does the catalogue. The rules on what a recipe may hold and name, and on contesting one, are unchanged.

## Alternatives rejected
- **A library of recipes that Hearth ships or suggests**: rejected in 0020 for runners, for two reasons. The catalogue's refusals are there to keep circumvention out, and a mistake is its owner's to answer for. Answering for code that Hearth does not review remains, and is accepted by the owner for the catalogue alone, not for the console every player receives.
- **Flatpak**, which some projects publish and nothing else: a second sandbox, a second set of system libraries of over a gigabyte, and a store of its own to keep up to date.
- **A manifest that some native games already ship for desktop launchers**: it covers three systems, asks for console keys by name and edits settings files. A recipe's author can start from one.
- **Running the project's own launcher**: windows, updates and file dialogs that a controller cannot be relied on to drive.
- **Install scripts**, as desktop game managers have: they run outside any sandbox and can do anything. What a recipe needs is a list of files and at most one preparation.
- **"Latest version" addresses**: the file changes under its SHA-256. Following a project is the work of the source.
- **Signed indexes**: a key the player cannot check at the first use, for a gain only when the hosting is taken over.
- **One generic page of options for every program**, or none: the player would set the language, the name and the buttons again in each.
- **Settings files that Hearth fills in**: each program has its own format, and Hearth would write over what the player changed. The recipe's script knows its program.
- **Actions that press a key of a keyboard**: InputPlumber can, but each controller would need a virtual keyboard beside its gamepad. A recipe can give the function a combination of buttons in the program's own settings.
- **Apps on a screen of their own**, or on a button of the system row: one more place to go to, for the few a console has, and the system row is for what every console has.
- **Apps among the games of the library**: a film client is not a game, and would be in the way in their tabs, counts and sorts.
- **An app that never lets the console sleep**, as a game: a menu left on a television would stay on all night.
- **A file picker of Hearth's for the films of a drive**, which would give the app one file at a time: the player would browse files, and the app could show neither posters nor the next episode.
- **Copying the films of a drive to the console**: a film takes gigabytes, and a drive is brought to be watched.
- **Sound as the sign that a film plays**: menus have music, and a film has silence.
- **A game kept paused behind an app**: two programs open at once, against the rule that one is, for memory that small consoles do not have.

## Consequences
- **"Developer mode and polish" gains**, after player engines and in this order: `hearth-native`, with recipes and their downloads from a drive; the pages and dialogs, to be designed; apps, with `network` and `drives`; sources and downloads last. The image gains `squashfs-tools` and `libarchive`. The protocols document each format when it is implemented, with an example that names no real program: [recipe.md](../../protocols/recipe.md) is the first.
- **Authors need a tool** that checks a recipe, fills in sizes and SHA-256, and writes an index. It reads them with the code of the console, and is not in the image (`hearth-recipe-tool`: it checks, packs and writes an [index](../../protocols/recipe-index.md), and filling in comes with the downloads).
- **`hearth-pc` and `hearth-native` share their layers**, in a crate of both from the start of the second.
- A file the player changed hides the one a later version brings, as for PC games.
- The player's files are kept, so that an update does not ask for them again. A prepared game takes the space of both.
- **Combinations need a patch of InputPlumber.** A mapping can already send several buttons, read in its source at the pinned commit, but it sends them 80 ms apart, for the shortcuts of another system. A second press or a change of focus in between would mix with the late ones, and one could reach the menus. With the patch, the buttons of a mapping are pressed at once, in order, and released at once, as a single one is. Unverified on a device.
- The image gains the Vulkan loader and drivers, which it does not have yet, and names the packages of [what it offers](#the-engine-hearth-native) that it has only as dependencies today, with the test that finds them. The games of 0032 need both.
- The page "Buttons" is to be designed for names longer than a button's mark, and for actions on no button ([content.md](../design/content.md#buttons-of-a-game)).
- To prove with the implementation, with a game and an app written for the tests: the overlays of four layers in the sandbox; running programs from the state partition; a controller through SDL; a preparation that fails, then succeeds; an update cut short; an installation without a network; an app that plays a video from a server of the test, keeps the console awake only while it plays, and sends its position before a pause; an app that does not ask for the notice, paused without a wait; an app that reads a drive plugged in while it is open, cannot write to it, and goes on when it is unplugged, even while the app is frozen with a file of it open; the activity of a controller seen by the compositor while an app has it, without which the console would sleep under a player who browses.

## What would change it
- A legal opinion against the catalogue, or a claim that its rules do not settle: it closes. Hearth changes only if the opinion also reaches sources, as the next point says.
- A legal opinion that adding a source makes Hearth answerable for what it lists: sources and downloads go, recipes with their downloads on a drive stay.
- Programs published for Windows only that are worth having: the engine of 0037 has the same layers, so a later format could name it.
- A game made for a USB accessory, which the sandbox does not give: a capability to decide for that kind of device, as 0020 says.
- Back buttons, on the controllers that have them: the best place for an action, but not among the twelve that 0034 moves.
- Programs that stop and wait for a text, and need to learn whether it was confirmed or cancelled: `text-input-v3` does not say it.
- An app whose sound must go on behind the menus, such as music: it would need a rule for a program that is not in front.
