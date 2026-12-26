<div align="center">

# Hearth

**A game console operating system for the PC you already own.**

Turn it on, pick up a controller, play.<br>
No desktop, no keyboard, no account, no network needed.

[What it does](#what-it-does) · [Project status](#project-status) · [Documentation](docs/README.md) · [Contributing](CONTRIBUTING.md)

<img src="docs/images/home.png" width="860" alt="The home screen of Hearth: a row of game covers, the picture of the current player above it, and buttons for importing games, settings and power below it">

</div>

Hearth turns a PC into a games console. It replaces the whole system, from the first picture on the screen to power off, with one interface made for a television or a handheld and driven entirely by a controller.

Classic games are its first library, and Windows games join them. They start from the home screen, wait for you when you go back to it, and keep their saves, as games made for the machine would. Hearth never asks you to configure anything, or to know what runs them.

> [!IMPORTANT]
> Hearth is in development, and **there is nothing to download yet**. It installs from a USB drive in virtual machines, and has never been tried on a real PC or handheld. Until the first release, the only way to get it is to [build it from source](CONTRIBUTING.md#build-and-test).

## What it does

<table>
<tr>
<td width="50%"><img src="docs/images/library.png" alt="The library, a grid of sixteen game covers"></td>
<td width="50%"><img src="docs/images/import.png" alt="The import screen, listing the four new games found on a USB drive"></td>
</tr>
<tr>
<td valign="top"><b>All your games in one place.</b> One library for every system, with the picture you put beside each game.</td>
<td valign="top"><b>Add games from a USB drive.</b> Plug it in, choose the games, and they are copied to the console.</td>
</tr>
<tr>
<td width="50%"><img src="docs/images/first-boot.png" alt="The date and time step of the first boot, the third of six"></td>
<td width="50%"><img src="docs/images/settings.png" alt="The settings, open on Display, with Sound, Controllers, Network, Language and region, and System below it"></td>
</tr>
<tr>
<td valign="top"><b>Ready in six steps.</b> Language, controller, clock, interface size, profile, games: the first boot takes you to the home screen.</td>
<td valign="top"><b>Settings in plain words.</b> The picture, the sound, the controllers and the language, without a technical menu.</td>
</tr>
</table>

- **Ten systems so far:** NES, Super NES, Mega Drive, Game Boy, Game Boy Color, Game Boy Advance, PlayStation, PSP, Nintendo DS and Nintendo 3DS. DS and 3DS games can use two displays, one for each screen.
- **Windows games too,** copied as a folder or installed by their own installer, with nothing to click. Those that ask questions while they install, or need a keyboard, do not work yet.
- **A controller is enough,** from the first boot to the last setting. Button hints match the Xbox, PlayStation or Nintendo controller in your hands, and each game can have its own button layout.
- **Games that fit your machine.** 3D and Windows games start at a size that the graphics chip should handle, and it follows what they really take as you play. A game that your machine cannot run, or not fast enough, says so in plain words.
- **HOME always answers.** One button takes you out of any game, and the game is still there when you come back.
- **A profile for each player,** with its own saves, play time and recent games. Names are typed with the controller, or with a finger on a touch screen.
- **Offline by design.** Everything works without a network, installation and updates included. Wi-Fi or a cable only adds convenience: updates over the network, and a clock that sets itself.
- **Wireless controllers and headphones,** paired over Bluetooth from the settings. A game waits when a player's controller turns off.
- **Hard to break.** The system is read-only and verified at startup, an update that cannot start gives way to the version before it, and a game that crashes does not take the console down with it. If the interface itself cannot start, a simple screen lets you restart or erase the console with the controller.
- **English and French,** with more languages to come.

Hearth comes without games: you bring your own.

## Project status

| Stage | What |
|---|---|
| **Works today,** in automated tests | Installing and updating from a USB drive, updating over the network, first boot, home, library, USB import, settings, player profiles, typing with a controller or by touch, the ten systems above, Windows games, PlayStation games of several discs, saves, several controllers, Wi-Fi, Bluetooth controllers and headphones, a second display, games sized to the machine |
| **In progress** | Managing storage, apps and native Linux games, a developer mode for the engines players bring themselves |
| **Next** | The beta |
| **Later** | PC game stores, NVIDIA graphics, and more consoles |

The automated tests play small games written for Hearth, the Windows one with Direct3D. No commercial game has been tested yet, on any system.

The target is any PC with a 64-bit Intel or AMD processor, desktop or handheld, that starts with UEFI and has AMD or Intel graphics. The [roadmap](ARCHITECTURE.md#milestones) says what each step must prove before it counts as done.

## Under the hood

Hearth is an image of Arch Linux with its own Wayland compositor, written in Rust, and an interface in Qt Quick. Each game runs in its own sandbox, through [libretro](https://www.libretro.com/) cores built from source, or through [Proton](https://github.com/CachyOS/proton-cachyos) for Windows games. The main branch is tested as a whole system: virtual machines start it and play it with a virtual controller.

[ARCHITECTURE.md](ARCHITECTURE.md) explains how the parts fit together, and the [documentation](docs/README.md) leads to everything else. To build Hearth or work on it, start with [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Hearth is free software under the [GPL-3.0-or-later](LICENSE). The [cores](docs/adr/0022-libretro-cores.md) and the [typeface, icons and button glyphs](docs/design/assets.md) it includes keep their own licences. The games in the pictures are free homebrew, [credited here](docs/images/README.md).

Hearth is an independent project, not affiliated with any console maker. Product names belong to their owners.
