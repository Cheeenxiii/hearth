# Recipes

A recipe says where a native game or an app is published, how to start it and
which files the player supplies
([ADR 0041](../docs/adr/0041-recipes.md)). `hearth-recipe` reads the format,
`hearth-library` the file that holds it, and `hearth-native` runs the program.
No page of the console offers to install one yet (Developer mode and polish).

A `.hearth-recipe` file is a ZIP archive of at most 16 MiB, 64 MiB unpacked,
that holds:

- `recipe.toml`, in UTF-8, at most 256 KiB;
- the cover it names, a still PNG or JPEG image of at most 8 MiB and 4,096
  pixels a side;
- files under `program/` and `home/`, laid over the program and its home
  directory, executable when the archive says so.

Anything else in it, a link, an entry for a directory, or two paths that differ
by case alone, refuses the recipe.

```toml
format = 1
id = "example-quest"
revision = 3
type = "game"
title = { en = "Example Quest", fr = "La Quête" }
version = "1.4.0"
licence = "GPL-2.0-only"
sources = "https://example.org/quest"
build = "official"

exec = ["{program}/bin/quest", "--data", "{file:original}", "--language={language}"]

[[download]]
url = "https://example.org/quest/1.4.0/quest-1.4.0.tar.xz"
size = 20000000
sha256 = "<64 hexadecimal digits>"
kind = "tar"
unpacked = 60000000
root = "quest-1.4.0"

[[file]]
id = "original"
label = "Your copy of Example Quest"
names = ["quest.dat"]

[settings.language]
other = "english"
fr = "french"
```

A key that is not below is an error, so a key added later raises `format`.

- A **text** is a string, or a table by language code (`fr`, `pt-BR`) with at
  least `en`; each has 1 to 200 characters, without control characters or
  others that do not show.
- A **path** is relative, of plain names with `/` between them.
- An **address** starts with `https://`.
- A **licence** has the syntax of an SPDX expression.
- An **id** is 1 to 64 of `a` to `z`, `0` to `9` and `-`. Those that start
  with `hearth-`, and the word "Hearth" in `builder` or `from`, are for
  Hearth's own apps ([ADR 0052](../docs/adr/0052-hearths-own-apps.md)).

## The program

| Key | Meaning |
|---|---|
| `format` | `1`, or `2` for a recipe with `touch`. A larger number needs a newer Hearth. |
| `id` | Names the game or app for good: its saves are kept under it. |
| `revision` | From 1; grows with each change of the recipe. |
| `type` | `game` or `app`. |
| `title` | A text. |
| `version` | The version of the program, shown in the details. |
| `cover` | Optional. The path of the cover in the file. |
| `network` | Optional, `false` by default. Whether the program has a network. |
| `drives` | Optional, for apps, `false` by default. Whether it reads the USB drives. |
| `touch` | Optional, for apps, `false` by default. Whether it can be used by touch alone, with a button to quit that a finger reaches from anywhere in it; the program then ends with the status 0 ([ADR 0058](../docs/adr/0058-home-by-touch.md)). |
| `keyboard` | Optional, for apps. `on-request`: the program enables `text-input-v3` only for a field the player chose, and the on-screen keyboard then opens by itself. |
| `licence`, `sources` | The licence of the program, and the address of the sources of this build. |
| `build` | `official`, or `rebuilt` or `modified` with `builder`, the name of who built it. |
| `exec` | The command line. The first element is `{program}/` and a path. |
| `environment` | Optional table of variables, for the program only. |

Hearth sets, and a recipe cannot: `HOME`, `LANG`, `WAYLAND_DISPLAY`, those that
start with `XDG_` or `HEARTH_`, `SDL_JOYSTICK_DISABLE_UDEV`, `APPDIR` when a
download is an AppImage, and the variables of systemd.

The program starts in `{program}`. What it writes there and in `{home}` is
kept for each player apart, over files that never change; what it writes in
`XDG_CACHE_HOME` can go at any time. The program ends with its last process. A first
process that ends with another status than 0, or by a signal, is a crash, and
ends the others. When the player closes it, every process gets SIGTERM, then
SIGKILL after 3 seconds.

## What a program finds

Its processor is x86-64: the image for 64-bit ARM has no engine for recipes
([ADR 0050](../docs/adr/0050-an-image-for-64-bit-arm.md)).

The image offers a program the files that
[recipe-offers.txt](recipe-offers.txt) names, and no other that it can count on:

- the libraries of glibc and of C++, and those for windows, graphics, video,
  fonts and sound, with the graphics drivers behind them;
- `bash`, also as `sh`, and the commands of `coreutils`, `findutils`, `grep` and
  `sed`;
- the certificate authorities.

It also offers the fonts `sans-serif` and `monospace`, through fontconfig, for
the characters of the languages of Hearth's interface.

It brings the rest. It draws on Wayland, since there is no X server, and can be
used with a controller alone. It looks for controllers in `/dev/input`: one
that knows them only through udev sees none, and needs another build.

## Downloads

One to 32 `[[download]]`. They are put together in the directory of the
program, and may share directories, but no other path: a file is never where
another has a directory. The files of the recipe
then replace what they bring.

The archives hold files, directories and links, 65,535 in all at most. A link is
relative and stays in its archive, and in the `root` when there is one: `..`
only starts it, and never leads above that directory.

| Key | Meaning |
|---|---|
| `url`, `size`, `sha256` | The address, the size in bytes and the SHA-256 of what is downloaded. |
| `kind` | `tar` (any compression `bsdtar` reads), `zip`, `appimage`, or `file`, kept as it is. |
| `unpacked` | Archives. The bytes it takes once unpacked, at most; with an `inner`, the bytes that either archive takes. |
| `inner` | Optional, `tar` and `zip`. The path of an AppImage in the archive, unpacked in its place. |
| `root` | Optional, archives. The directory whose content is taken; that of the AppImage when there is an `inner`. |
| `name`, `executable` | `file`. Its name, and optionally whether it can be executed. |
| `into` | Optional. The directory of the program it goes in. |
| `from`, `licence`, `sources` | All or none. Who publishes a part that the project of the program does not, its licence, and the address of its sources, or its page. |

## The player's files

One optional `[[file]]` for each thing the player supplies, 32 at most. No two have the same
`place`, whatever the case, nor is one below another.

| Key | Meaning |
|---|---|
| `id` | Names it in placeholders, and from one revision to the next. |
| `label` | A text that says what is asked. |
| `names` | The files offered: those with one of these names, whatever their case. |
| `extensions` | Or those with one of these extensions, given in lowercase without a dot. |
| `folder_with` | Or the folders that directly hold a file of this name, taken whole; never a whole drive. |
| `optional` | Optional, `false` by default. Whether the player may go on without it. |
| `place` | Optional. Where the program looks for it: `home/<path>` or `program/<path>`. One that ends with `/` goes with `names`, and keeps the name as the recipe spells it. |

`[prepare]`, optional, has the `exec` of a command that runs once after the
installation, without display, sound, devices, drives or network, and `space`,
the bytes it writes at most. Status 0 is success. A line `progress <0 to 1>`
in its output, standard error included, moves the bar. After another status
the player sees the last 20 lines of that output, and can choose other files. It writes 65,535 files, directories and links at most, and its cache
counts but is not kept.

## Placeholders

In any argument or variable, any number of times. A brace has no other use.

| Placeholder | Value |
|---|---|
| `{program}`, `{home}` | `/run/hearth/program`, `/run/hearth/home` |
| `{file:<id>}` | A file without a `place`: `/run/hearth/files/<id>`, with the extension of what the player chose. An argument or a variable that names one the player went without is left out. |
| `{drives}` | `/run/hearth/drives`, for an app with `drives` |
| `{language}` | A code such as `fr` |
| `{interface_size}` | `standard`, `large` or `larger`: 1, 1.15 and 1.3 times |
| `{reduced_motion}`, `{fill_screen}`, `{vibration}` | `true` or `false` |
| `{picture}`, `{surround}` | As in the [engine manifest](engine-manifest.md) |
| `{button_labels}` | Apps: `position`, `xbox`, `playstation` or `nintendo` |
| `{confirm_button}` | Apps: `bottom` or `right` |
| `{player}` | The name of the profile. An argument that has it starts with something other than a setting, since the player may have typed an option. |

The settings, and `{drives}`, are not for `prepare`, which also lacks the
variables that use them. They have the values of when the program starts.

`[settings.<name>]`, optional, for any of them but `player`, gives the
program's word for each value, and `other` for any value not listed.

## How it fits the console

| Key | Meaning |
|---|---|
| `marks` | Optional, for games: whose button marks the game shows, `xbox`, `playstation` or `nintendo`. |
| `[[action]]` | Optional, for games: a `name`, a text; `sends`, one to four [positions](engine-manifest.md#buttons) pressed together; optionally `at`, the position of the button it is on at first. No two have the same `sends`, nor the same `at`. |
| `[shared]` | Optional: an `id`, a `title` and a `place` under `home/`, a directory that a player's games with the same `id` share. Nothing the recipe or the player supplies goes there, or is a file where one of its parent directories is. |
| `[saves]` | Optional: `local`, the paths under `home/` or `program/` of what the program keeps for one console alone ([ADR 0046](../docs/adr/0046-saves-and-profiles-across-consoles.md)). |

## What an app can be told

An app finds in `HEARTH_APP` the path of a Unix stream socket. It has one
connection at a time: a new one closes the one before, and starts afresh, with
`pause-notice` to send again. Each message is a line of UTF-8. The app ignores a line
it does not know: a later Hearth may add some. A line the app has no reason to
send, or an app that stops reading, closes the connection.

| From Hearth | Meaning |
|---|---|
| `button_labels <value>` | On connection and at each change, the value of `{button_labels}` |
| `confirm_button <value>` | The same for `{confirm_button}` |
| `pause` | For an app that sent `pause-notice`: it is about to be frozen, for HOME, sleep or any other cause. |
| `resume` | For the same app: it runs again. |

| From the app | Meaning |
|---|---|
| `pause-notice` | It wants to know of each pause before it comes. Sent once. |
| `ready` | It is done with what a `pause` asks of it: one for each, even late. Hearth waits one second at most for this. |

An app that plays a film says so with the Wayland protocol
`idle-inhibit-unstable-v1`, on a surface it shows. Otherwise the console dims
and goes to sleep once the player has pressed nothing for a while, in the middle
of the film too. After four hours without a press, it does in any case.

## For authors

```sh
cargo run -p hearth-recipe-tool -- check <directory>...
cargo run -p hearth-recipe-tool -- pack --output <directory> <directory>...
cargo run -p hearth-recipe-tool -- index --name <name> --output <directory> <directory>...
```

A recipe is written as a directory, named by its id, that holds what the file
will. `check` says what is wrong with it, without the network. `pack` writes
the file, the same for the same content. `index` writes the files and their
[index](recipe-index.md). None takes a recipe that bears Hearth's name, but
`index` with the `--number` of a list of Hearth's own apps.
