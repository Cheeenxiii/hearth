# Architecture decision records

Each record is short: context, decision, alternatives rejected, consequences, what would change it.

| No. | Title | Status |
|---|---|---|
| [0001](0001-mkosi-on-pinned-arch.md) | mkosi on a pinned Arch base | accepted, amended, also by 0019, 0022, 0027, 0028, 0045 and 0050 |
| [0002](0002-logind-session-labwc-kanshi.md) | logind session, labwc and kanshi | superseded by 0006 |
| [0003](0003-femtovg-gpu-rendering.md) | GPU rendering with femtovg instead of Skia | superseded by 0010 |
| [0004](0004-hardware-profiles-as-data.md) | Hardware profiles as data, selected by DMI | superseded by 0009 |
| [0005](0005-four-level-cloud-validation.md) | Four-level cloud validation | accepted, amended, also by 0033 and 0050, detailed by 0061 |
| [0006](0006-in-house-smithay-compositor.md) | In-house compositor on Smithay | accepted, amended by 0015, 0016, 0032 and 0056 |
| [0007](0007-games-as-transient-systemd-units.md) | Games as transient systemd units, two-phase pause | accepted, amended by 0066 |
| [0008](0008-no-in-house-privileged-code.md) | No in-house privileged code | accepted, amended by 0015, 0028, 0045 and 0047 |
| [0009](0009-inputplumber-and-standard-hardware-knowledge.md) | InputPlumber owns controllers; hardware knowledge in standard places | accepted, amended by 0011 |
| [0010](0010-ui-toolkit-by-prototype.md) | UI toolkit decided by prototype: Qt Quick | accepted, amended by 0016 |
| [0011](0011-input-focus-in-the-compositor.md) | Input focus policy lives in the compositor | accepted, amended, also by 0038 and 0041, extended by 0023, 0035 and 0058 |
| [0012](0012-shell-protocol-input-and-outputs.md) | Controller labels, primary output, idleness and HOME keys in the shell protocol | accepted, amended, also by 0026, extended by 0038, 0041, 0044 and 0058 |
| [0013](0013-game-saves.md) | Game saves: one atomic container per game, committed shortly after each change | accepted, amended, also by 0029 |
| [0014](0014-no-splash-before-the-compositor.md) | Nothing draws between the firmware and the compositor | accepted, with an exception in 0061 |
| [0015](0015-text-is-a-client-surface.md) | Text is always a client's surface | accepted, amended by 0026 |
| [0016](0016-game-host-draws-around-the-picture.md) | The game host draws what surrounds the picture | accepted, amended by 0024 and 0032 |
| [0017](0017-shell-restart-and-output-power.md) | Retained frames across shell restarts, output power from the shell | accepted, amended by 0026 |
| [0018](0018-game-library.md) | Game library: one database, games by id, titles from an open catalog, packages for art | accepted, amended by 0021, 0029, 0031, 0055 and 0057 |
| [0019](0019-usr-image-and-state-partition.md) | The image carries /usr; state lives on a root partition created at first boot | accepted, amended, also by 0027 |
| [0020](0020-offline-first-and-player-engines.md) | Offline first, online as a bonus; player engines in developer mode | accepted, amended by 0041, 0047, 0051, 0053, 0056 and 0070 |
| [0021](0021-game-visuals.md) | Game visuals: the package's cover, then an image beside the game, then a plain tile | accepted |
| [0022](0022-libretro-cores.md) | One libretro core per system, built by Hearth from pinned sources | accepted, amended, also by 0039 and 0048 |
| [0023](0023-controllers-in-the-shell-protocol.md) | Controllers, player order and raw input in the shell protocol | accepted, amended by 0047, extended by 0058 |
| [0024](0024-original-screen.md) | "Original screen": the game host renders the screen each system was made for | accepted, amended |
| [0025](0025-navigation-graph-tooling.md) | Navigation graph tooling: Python for the generator and the static checker | accepted |
| [0026](0026-display-switching-without-dialogs.md) | Display switching without dialogs | accepted, amended by 0047 |
| [0027](0027-verified-system-in-two-slots.md) | The system is a verified image in one of two fixed slots | accepted |
| [0028](0028-updates-and-installation-by-systemd.md) | systemd-sysupdate and systemd-repart write the disk, the shell drives them | accepted, extended by 0049, 0060 and 0061, amended by 0057 |
| [0029](0029-player-profiles.md) | Player profiles: saves in a directory per profile, play history in the library database | accepted, amended by 0041 and 0046 |
| [0030](0030-interface-translations.md) | Interface translations with Qt Linguist, following the system locale | accepted |
| [0031](0031-games-of-several-files.md) | Games of several files: a directory per game, one id over its data, copies that resume | accepted, amended by 0041, 0051, 0054 and 0055 |
| [0032](0032-windows-games-through-proton.md) | Windows games run in Proton, drawn straight on the compositor | accepted, amended by 0048 and 0056 |
| [0033](0033-main-is-the-unstable-line.md) | Main is the unstable line, and only tested snapshots of it are published | accepted, amended, also by 0060 |
| [0034](0034-button-layouts-of-games.md) | Button layouts of games are InputPlumber profiles loaded while the game has focus | accepted, amended by 0041, 0044, 0070 and 0071 |
| [0035](0035-on-screen-keyboard.md) | The shell draws the on-screen keyboard; touch goes through the compositor | accepted, amended by 0041, 0042 and 0056, extended by 0058 |
| [0036](0036-networkmanager-for-an-optional-network.md) | NetworkManager for a network that stays optional | accepted, amended, also by 0049 and 0052 |
| [0037](0037-the-engine-for-windows-games.md) | The engine for Windows games: Proton's own launch script over three layers | accepted, extended by 0041 and 0054, amended by 0055 |
| [0038](0038-home-goes-home.md) | HOME goes home, holding it opens quick access over a game that goes on | accepted, amended by 0041 and 0066 |
| [0039](0039-licence-notices-from-the-build.md) | The build writes the licence notices of the image | accepted |
| [0040](0040-cores-that-draw-with-the-gpu.md) | Cores that draw with the GPU get an OpenGL ES context of their own | accepted, amended by 0043 |
| [0041](0041-recipes.md) | Recipes: native games, apps and player engines | accepted, amended, also by 0044, 0046, 0051, 0052, 0053, 0062 and 0070, extended by 0058 |
| [0042](0042-a-shared-interface-library.md) | Hearth's interface library is shared from its repository | accepted, amended |
| [0043](0043-cores-that-draw-with-vulkan.md) | Cores may draw with Vulkan, and the host copies their picture into its own texture | accepted, amended by 0081 |
| [0044](0044-confirm-follows-the-controller.md) | Confirm is the button the controller's maker uses, unless the player keeps the bottom one | accepted |
| [0045](0045-one-kernel-with-a-tracked-series.md) | One kernel for every machine, Arch's with a short tracked series of patches | accepted, amended by 0050 and 0069 |
| [0046](0046-saves-and-profiles-across-consoles.md) | Saves and profiles that another console recognises | accepted, amended by 0070 |
| [0047](0047-a-phone-as-second-screen.md) | A phone, a tablet or a laptop as the second screen | accepted, amended by 0053 and 0070 |
| [0048](0048-what-a-machine-can-run.md) | What a machine can run is read from its drivers, then measured in play | accepted, amended by 0081 |
| [0049](0049-updates-over-the-network.md) | Updates over the network come from the latest release, by the path of the USB drive | accepted, extended by 0060 |
| [0050](0050-an-image-for-64-bit-arm.md) | One image for 64-bit ARM, built like the other | accepted, amended by 0059 and 0069, completed by 0082 |
| [0051](0051-one-place-to-add-games-and-apps.md) | One place to add games and apps, one list of transfers | accepted, amended by 0056 and 0070 |
| [0052](0052-hearths-own-apps.md) | Hearth offers its own apps, from a signed list | accepted, amended |
| [0053](0053-catalogues-for-every-player.md) | Catalogues are open to every player, player engines stay in developer mode | accepted |
| [0054](0054-installers-of-windows-games.md) | Installers of Windows games: run without a display, into the game's own layer | accepted, completed by 0055, amended by 0056 |
| [0055](0055-updates-and-add-ons-of-imported-games.md) | Updates and add-ons of imported games: a new state of the game beside the previous one | accepted |
| [0056](0056-a-pointer-moved-by-the-controller.md) | A pointer moved by the controller, for installers that ask | accepted, not built |
| [0057](0057-games-on-a-second-drive.md) | Games on a second drive, which Hearth prepares and udisks2 mounts; saves stay on the console | accepted |
| [0058](0058-home-by-touch.md) | An app opened by touch, and a built-in keyboard that turns off when it is folded back | accepted |
| [0059](0059-arm-machines-from-device-trees.md) | The ARM machines are found in Linux's device trees | accepted, no machine tried |
| [0060](0060-releases-signed-outside-ci.md) | A release is built and tested under its number, then signed outside CI | accepted |
| [0061](0061-a-drive-that-tests-a-machine.md) | A drive that tests a machine, and writes its report on itself | accepted |
| [0062](0062-music-behind-a-game.md) | Music goes on behind a game, from an app without a window | accepted, not built |
| [0063](0063-stores-installed-apart.md) | A store is installed apart and puts its games in the library | proposed |
| [0064](0064-steam-as-valves-own-client.md) | Steam: Valve's own client, one program in front like a game | proposed |
| [0065](0065-gog-and-itch-io.md) | GOG and itch.io, two more stores of the same kind | proposed |
| [0066](0066-games-of-a-computer.md) | The games of a computer are played by an engine of Hearth | accepted, partly built |
| [0069](0069-a-family-with-a-kernel-of-its-own.md) | A family of machines can have its own kernel, in an image of its own | proposed |
| [0070](0070-one-home-of-paired-devices.md) | One home of paired devices, and one keeper for each thing they share | accepted, not built |
| [0071](0071-the-controls-a-machine-has.md) | The controls of a machine come from a sheet of data | accepted, not built |
| [0072](0072-keeping-every-part-current.md) | Every part is listed, and what depends on Hearth is tried against it | accepted |
| [0081](0081-a-machine-with-two-gpus.md) | On a machine with two GPUs, each game takes the one that suits it | accepted |
| [0082](0082-how-a-chromebook-starts.md) | A Chromebook with a Snapdragon 7c starts through U-Boot | accepted, not tried on a machine |
