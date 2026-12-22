<div align="center">

# Hearth

**A game console operating system for the PC you already own.**

Turn it on, pick up a controller, play.<br>
No desktop, no keyboard, no account, no network needed.

[What it does](#what-it-does) · [Project status](#project-status) · [Documentation](docs/README.md) · [Contributing](CONTRIBUTING.md)

<img src="docs/images/home.png" width="860" alt="The home screen of Hearth: a row of game covers, with buttons for importing games and for settings below it">

</div>

Hearth turns a PC into a games console. It replaces the whole system, from the first picture on the screen to power off, with one interface made for a television or a handheld and driven entirely by a controller.

Classic games are its first library. They start from the home screen, pause when you press HOME and keep their saves, as games made for the machine would. Hearth never asks you to configure an emulator, or to know that there is one.

> [!IMPORTANT]
> Hearth is in development and **cannot be installed yet**. So far it has only run in virtual machines, never on a real PC or handheld.

## What it does

<table>
<tr>
<td width="50%"><img src="docs/images/game.png" alt="A game running full screen"></td>
<td width="50%"><img src="docs/images/home-menu.png" alt="The HOME menu open beside a paused game, with Resume, Home, Close game, volume and Power"></td>
</tr>
<tr>
<td valign="top"><b>Just the game.</b> It fills the screen, sharp, smoothed, or as its original screen showed it.</td>
<td valign="top"><b>HOME always answers.</b> One press pauses the game. Resume it, go back home, or close it.</td>
</tr>
<tr>
<td width="50%"><img src="docs/images/library.png" alt="The library, a grid of game covers"></td>
<td width="50%"><img src="docs/images/import.png" alt="The import screen, listing the new games found on a USB drive"></td>
</tr>
<tr>
<td valign="top"><b>Your games, with their art.</b> One library for every system, with the picture you put beside each game.</td>
<td valign="top"><b>Add games from a USB drive.</b> Plug it in, choose the games, and they are copied to the console.</td>
</tr>
</table>

- **Six systems so far:** NES, Super NES, Mega Drive, Game Boy, Game Boy Color and Game Boy Advance.
- **A controller is enough,** from the first boot to the last setting. Button hints match the Xbox, PlayStation or Nintendo controller in your hands, and each game can have its own button layout.
- **Offline by design.** Everything works without a network. Going online will only ever be an extra.
- **Hard to break.** The system is read-only and verified at startup, and a game that crashes does not take the console down with it.
- **English and French,** with more languages to come.

Hearth comes without games: you bring your own.

## Project status

| Stage | What |
|---|---|
| **Works today,** in automated tests | First boot, home, library, USB import, settings, the six systems above, saves, several controllers, a second display |
| **In progress** | Installing and updating from a USB drive, player profiles, Bluetooth controllers and Wi-Fi |
| **Next** | Windows games, PlayStation, Nintendo DS and 3DS, on one or two screens |
| **Later** | PC game stores, and more consoles |

The target is any PC with a 64-bit Intel or AMD processor, desktop or handheld, that starts with UEFI and has a graphics chip supported by Mesa. The [roadmap](ARCHITECTURE.md#milestones) says what each step must prove before it counts as done.

## Under the hood

Hearth is an image of Arch Linux with its own Wayland compositor, written in Rust, and an interface in Qt Quick. Each game runs in its own sandbox, through [libretro](https://www.libretro.com/) cores built from source. The main branch is tested as a whole system: virtual machines start it and play it with a virtual controller.

[ARCHITECTURE.md](ARCHITECTURE.md) explains how the parts fit together, and the [documentation](docs/README.md) leads to everything else. To build Hearth or work on it, start with [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Hearth is free software under the [GPL-3.0-or-later](LICENSE). The [cores](docs/adr/0022-libretro-cores.md) and the [typeface, icons and button glyphs](docs/design/assets.md) it includes keep their own licences. The games in the pictures are free homebrew, [credited here](docs/images/README.md).

Hearth is an independent project, not affiliated with any console maker. Product names belong to their owners.
