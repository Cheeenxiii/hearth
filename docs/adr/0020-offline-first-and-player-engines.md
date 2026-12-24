# 0020: Offline first, online as a bonus; player engines in developer mode

Status: accepted (2026-12-21), amended by [0041](0041-recipes.md) (recipes, for engines, native games and apps, sources the player adds, and a catalogue by the project owner), by [0047](0047-a-phone-as-second-screen.md) (one service listens once the player added a device as second screen), by [0051](0051-one-place-to-add-games-and-apps.md) (a transfer may say that it waits for the network), by [0053](0053-catalogues-for-every-player.md) (catalogues, with their games and apps, outside developer mode), by [0056](0056-a-pointer-moved-by-the-controller.md) (an installer that asks may show its window) and by [0059](0059-the-network-of-a-program.md) (how an engine has a network)

## Context
Hearth has been described as an offline console:
- the production image has no network;
- updates come on a USB drive;
- the clock is set by hand;
- game units have no network ([engine manifest](../../protocols/engine-manifest.md#sandbox)).

The product owner has stated the intent more precisely: working offline is not a restriction to impose but a property to keep. Every part of the system is designed to work without a network. Online features are welcome as a bonus: easier updates, and PC stores such as Epic. Everything must work with a controller alone.

Players may also want to bring an engine (a runner) that Hearth does not ship. Today every engine:
- is a manifest under `/usr/share/hearth/engines/`, on the verified `/usr`;
- runs systems from a closed list;
- implements [`org.hearth.Game1`](../../protocols/dbus/org.hearth.Game1.xml) and reports readiness with `sd_notify`.

[ADR 0007](0007-games-as-transient-systemd-units.md) already expects an opaque engine to fit: it is frozen by its cgroup, and the compositor withdraws its input.

The project's legal review of what Hearth may provide (2026-12-21, kept outside the repository) sets the frame. As that review summarises it:
- Running a program the player installed is lawful.
- Providing, naming or promoting a means to circumvent a technical protection is an offence under the law that protects such measures. Console keys and encryption are such protections (CJEU C-355/12).
- A libretro core loaded into `hearth-emu` forms one program with it under GPL-3.0-or-later. A runner in its own process has no licence constraint towards Hearth.

The game unit sandbox makes the file system read-only (`ProtectSystem=strict`) but leaves it readable. A game can therefore read `/var/lib/hearth/`: the library database and every other game's saves. This was acceptable while every engine was shipped and reviewed. It is not acceptable once a player can run code nobody reviewed.

## Decision

### Everything with a controller
Every flow in this record works with a controller alone, with no keyboard or mouse. That covers network setup, store sign-in, installing and launching games, turning developer mode on, managing engines, and importing files for them.
- **Text entry.** Text, such as a Wi-Fi password or an account, is typed on an on-screen keyboard drawn by the shell. [0035](0035-on-screen-keyboard.md) describes it.
- **Store sign-in.** It runs in the shell's own pages.
  - When the store offers one, the shell uses a flow that needs no browser on the console: a code shown on screen and entered on another device.
  - Otherwise the shell uses a controller-driven web view limited to the store's sign-in page. That view is decided in the store's ADR.
- **PC installers.** They run unattended, without an installer window; one that asks a question may be opened, with a pointer moved by the controller ([0056](0056-a-pointer-moved-by-the-controller.md)). Steam is shown only in its controller interface, Big Picture.
- **Player engines.** A player engine must start the game it is given (`{content}`) without a menu of its own, and it reads controllers as any engine does ([engine input](../../protocols/engine-input.md)). Hearth cannot check this. An engine that needs a keyboard or mouse cannot be used on Hearth; developer settings say so where engines are described.

A store or an installer that cannot be used with a controller alone is not integrated.

### Offline first
- **Nothing depends on the network.**
  - A feature that works offline never starts to need the network.
  - An online feature that does what an offline one already does keeps the offline one: the USB drive stays the reference path for updates.
  - A feature that is online by nature, such as a store, adds to the console without anything else depending on it. Its games start without the network whenever the store allows.
  - Nothing waits for connectivity, polls for it, or tells the player about its absence.
  - Losing the network during play is never an error screen.
- **The network is off until the player sets it up**: Wi-Fi in Settings, a cable by plugging it in ([0036](0036-networkmanager-for-an-optional-network.md), amended 2026-12-23). The production image gains a network stack with the first online feature. That feature's ADR chooses the stack, for example NetworkManager, or iwd with systemd-networkd. The shell drives the stack over D-Bus, authorized by polkit, with no privileged code of Hearth's ([0008](0008-no-in-house-privileged-code.md)). Wi-Fi is set up in Settings, never in first boot.
- **Online services are system services or units, never the compositor or the shell.**
  - Network updates use systemd-sysupdate with an HTTPS source, and the same signed images and verification as the USB path.
  - When the network is up, systemd-timesyncd keeps the clock. The manual editor stays.
- **A PC store is two parts:**
  - a store service: a sandboxed user unit with network access and its own state directory for credentials, under the user's home (`StateDirectory=`), outside `/var/lib/hearth` and hidden from game units by `ProtectHome=`. It adds the store's games to the library;
  - an engine that runs those games.

  Epic goes through Legendary. Steam goes through Valve's official client: Hearth downloads its installer from Valve when the player turns Steam on, and the client then updates itself in its own state directory. The client is never in the image, so Hearth redistributes nothing of Valve's. Because the client both signs in and runs games, it serves as Steam's store service and its engine; Steam's ADR decides how its units divide the two. Unverified until a store's ADR: that each store's terms allow this, that each store can be signed in with a controller alone, and that the Steam client runs sandboxed (32-bit libraries, its own updates). PC stores stay out of scope before beta.
- **Games have no network unless their engine declares it.** An engine manifest may set `network = true`. [0059](0059-the-network-of-a-program.md) replaces how it works: the game keeps a network of its own, which is joined to the console's.
  - **What its game units gain.** They keep every restriction of the sandbox except the following:
    - `PrivateNetwork=` is lifted.
    - The allowed address families are `AF_UNIX`, `AF_INET`, `AF_INET6` and `AF_NETLINK`. Name lookups with `AI_ADDRCONFIG` read interfaces over netlink.
    - `IPAddressDeny=localhost link-local multicast` with `IPAddressAllow=127.0.0.53` keeps the console's own loopback services out of reach, except the resolver stub.
    - `/run/systemd/resolve/stub-resolv.conf` is bound back read-only, since `/run` is otherwise empty.
  - **What remains reachable.** The local network, including the console's own addresses on it, and abstract-namespace UNIX sockets of the host, which `PrivateNetwork=` hid.
  - **The rule that protects the console.** On the production image, no Hearth service and no store service listens on a TCP or UDP socket or on an abstract UNIX socket; they use UNIX sockets with file system paths only. The address filter is a second line of defence.
  - **Unverified until a level 3 scenario:**
    - that a user manager can apply the eBPF address filter (systemd does not say, and a filter it cannot apply has no effect);
    - that the image's `/etc/resolv.conf` points to the stub file;
    - that lookups work with the resolver's Varlink socket hidden;
    - that the image keeps the listening rule above.

    The first engine that declares `network` does not ship until these hold, or until that engine's ADR accepts what they leave open.
  - **Who declares it.** Emulation engines never do. Whether a game reaches the network is a property of its engine, shown in developer settings for player engines. It is never a per-game toggle the player must manage.

### Player engines
- **A generic mechanism, nothing more.** Hearth provides a way to run an engine the player brings, as its own program in its own unit, never inside `hearth-emu`.
  - Hearth never names, provides, lists, links, downloads or promotes a particular runner, and it publishes no compatibility list.
  - Its documentation shows the format with a neutral example that names no real runner.
  - The project repository accepts no runner. The one exception among the repositories of its owner is [the catalogue of 0041](0041-recipes.md#a-catalogue-by-the-project-owner), which Hearth neither ships nor links.
  - Hearth defines system ids only for systems its shipped engines run. Any other system exists on a console only because a player engine declares it.
- **Developer mode.** Settings > System > "Developer mode" is off by default. It lies outside the principle that the player forgets emulation: developer settings show engines by the names their manifests give.
  - **Turning it on** is a deliberate action, confirmed in a dialog. The dialog says that engines added by the player are not checked by Hearth, may use the network if they declare it, and are contained only by the game sandbox.
  - **While it is off,** the shell loads no player engine. Games that no loaded engine runs stay in the library but are not shown, and their saves are kept. That includes games of a known system whose chosen engine is a player engine: they go back to the shipped engine if there is one. The off state is the shell's rule, not a protection: the console belongs to the player, whose own account can write these directories.
  - **A factory reset** turns developer mode off and deletes player engines with the rest of the state partition ([0019](0019-usr-image-and-state-partition.md)).
- **Installation.** A player engine arrives on a USB drive as a `.hearth-engine` file: a ZIP archive holding `engine.toml` at its root and the engine's files. Developer settings list the `.hearth-engine` files on a mounted drive, found by the same scan as games ([0018](0018-game-library.md)), and install the chosen one.
  - **Checks.** The archive passes the ZIP checks of 0018, and more:
    - Entry names are relative paths without `..`, without empty or `.` components, and in UTF-8.
    - Symbolic links and other special entries are refused.
    - A file is installed with mode 0755 if the archive marks it executable, otherwise 0644.
    - Names that differ only in case, or that hold NUL or `\`, are refused.
    - The archive holds at most 65,535 entries and 4 GiB in all, counted on the bytes written, not on declared sizes. It must fit with 512 MB left free.
    - Each entry's CRC-32 is checked while it is copied.
    - Only files ending in `.hearth-engine` are read as engine archives. The game scan skips them, and it treats any other archive as a game archive, whether or not it holds `engine.toml`.
  - **Errors.** They are reported as for packages: "Damaged file", "Needs a newer Hearth", "Not enough space".
  - **Copy.** The files are copied into `/var/lib/hearth/engines/<id>/` through the same staging, sync and rename sequence as a game, so an engine is never half-installed.
  - **Developer settings** list installed engines, each with its name, its systems, whether it uses the network, and why it is not loaded if its manifest is refused. They also remove engines. The removal that player engines need must remove the engine's cache directory too.
  - **Other ways in.** Hearth ships none. On the development image, SSH can place an engine in the same directory.
- **Manifest.** `engine.toml` takes every key and placeholder of the [engine manifest](../../protocols/engine-manifest.md), plus the following:

  ```toml
  format = 1                       # player engine format; a larger value needs a newer Hearth
  id = "example-runner"            # [a-z0-9-], 1 to 32 characters
  name = "Example Runner"          # shown in developer settings only
  control = "none"                 # "game1" (default) or "none"
  network = false                  # see Offline first
  import_dir = "user"              # optional: where imported files go, under {engine_data}
  systems = ["x-example"]
  exec = ["{engine_dir}/bin/runner", "--data", "{engine_data}", "--saves", "{save_dir}", "{content}"]

  [system.x-example]               # a system Hearth does not know
  name = "Example System"
  extensions = ["exa"]
  ```

  - **Name.** `name` follows the title rules of 0018, at most 60 characters.
  - **`systems`.** It lists every system the engine runs, known or declared. A declared system has a `[system.<id>]` table with its display name and its extensions. A declared id starts with `x-`, a prefix Hearth never uses, and otherwise uses `[a-z0-9-]`. A later Hearth can therefore never take it over.
  - **Extensions.** Rules:
    - `zip`, `hearth` and `hearth-engine` are reserved.
    - An extension that a known system uses is refused, and so is the engine.
    - Two loaded player engines declaring one extension are both refused, as two shipped engines claiming one system are.
    - An accepted extension joins the library's extension table while the engine is loaded. Games of a declared system take their title from their package or file name, and their generated tile.
  - **Engine directories.**
    - `{engine_dir}` is the engine's installed directory, read-only to its games. `exec[0]` must be inside it.
    - `{engine_data}` is the engine's data directory, `/var/lib/hearth/engine-data/<id>/`, shared by its games, read-write to them, and never read by Hearth. A runner keeps there whatever files it needs.
    - `{save_dir}` is a per-game directory, as for any engine. The save contract of [0013](0013-game-saves.md) and the `saves` table apply only to engines that implement `Game1`.
    - An engine runs against the image's libraries, which may change with any update, so it should bring its own. Unverified: that the state partition is mounted with execution allowed.
  - **Control.** `control = "none"` makes an opaque engine:
    - Its unit runs `/usr/bin/catatonit -- <exec>`. `catatonit`, a minimal init from the distribution, is PID 1 of the unit's PID namespace. It forwards SIGTERM to the program and reaps its children. A program that is PID 1 itself would ignore SIGTERM.
    - The unit is `Type=exec`, without `NotifyAccess=`. The start completes once `catatonit` runs. A program that cannot be executed therefore shows as an end of the unit, a crash, not as a failed start.
    - There is no control socket and no readiness signal. The shell's launch screen waits for the game's first window and can be cancelled with the controller; its time limit belongs to the design documents.
    - The unit's environment carries `HEARTH_CONTROL=none`, so a restarted shell recovers it as opaque from the unit alone, even if its manifest is gone.
    - A pause is the cgroup freeze alone and reports `PausedSave::Unanswered`.
    - A stop is SIGTERM, then SIGKILL after 5 s.
    - An end that follows a stop the shell requested is a normal stop, whatever its status. Any other end is a normal exit if its status is 0, and a crash otherwise.
    - No promise is made about its saves.

    The key is open to shipped engines too, but each shipped engine implements `Game1`.
  - **Engine id.** It is `id`, never the archive's file name, and names the engine's directories, its units' `HEARTH_ENGINE` and the journal field.
    - An id a shipped engine uses is refused.
    - Installing an archive whose id is installed replaces that engine, unless one of its games is running.
  - **Keys.** `saves` is refused with `control = "none"`. `format`, `id`, `name` and `import_dir` and `[system.*]` tables are refused in shipped manifests.
- **Removal while playing.** Removing an engine, or turning developer mode off, while one of its games runs leaves that game running until it ends.
- **Choosing an engine.** Two shipped engines claiming one system remain an error. A player engine may also run a known system. Developer settings then choose which engine runs it, and the shipped engine is the default. The choice is a field of the shell's settings.
- **Importing files for an engine.** If an engine's manifest sets `import_dir`, developer settings offer "Import files". The player browses a mounted drive with the controller, picks files, and the shell copies them unchanged into `{engine_data}/<import_dir>/`, under their names on the drive.
  - Hearth does not recognise, validate, rename, extract or name these files. Only the runner reads them.
  - This is how a runner receives, from the player, the files it needs. Hearth never learns what the files are.
  - `import_dir` is a relative path of plain components. The shell opens it beneath `{engine_data}` without following symbolic links (`openat2` with `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS`), since the runner writes that tree.
  - Files are copied flat, through the staging, sync and rename sequence of an install. A name already taken by a directory, a link or a special file is skipped, and the 512 MB free-space rule applies.
- **Isolation is the same.** A player engine's game runs in its own process, outside the shell and every other engine, in the same transient unit, slice, sandbox and security context as any game. The unit sets `LogExtraFields=HEARTH_ENGINE=<id>`, so its journal entries carry the engine id.
  - `/var/lib/hearth` is replaced in every game unit by an empty `TemporaryFileSystem=`. Only what the game needs is bound back: its content and its save directory, plus for a player engine `{engine_dir}` read-only and `{engine_data}` read-write. All of them are under `/var/lib/hearth`.
  - This hiding applies to shipped engines as well. It is unverified until the level 3 scenario.
- **No official signature.** Hearth does not sign, verify or vet player engines. It checks only that the archive and its manifest are well formed. dm-verity covers `/usr` only; player engines live in the state partition.

## Alternatives rejected
- **Desktop windows of stores and installers, with a mouse emulated by the controller**: this is a desktop on a console, against the principle that the system is never visible. [0056](0056-a-pointer-moved-by-the-controller.md) accepts it as a last resort for installers.
- **An online account or connection at first boot**: it makes the network a requirement.
- **Network for every game unit**: it widens what every game can reach, for engines that need nothing.
- **Loading player cores into `hearth-emu`**: Hearth would run code it does not review inside its own GPL program. A separate program has no licence tie to Hearth, and its crash touches nothing else.
- **A curated or community list of runners**:
  - Naming or promoting a runner exposes Hearth to the circumvention offence when that runner needs keys.
  - It also makes Hearth answerable for code it does not review.

  0041 departs from this for a catalogue that the project owner publishes and answers for, outside Hearth.
- **Recognising particular files among imported ones** (detection, validation, guidance): Hearth would be providing a means of circumvention, whatever the player's own rights. The import stays a copy of files Hearth does not interpret.
- **Signing player engines, or a registry of developer keys**: a gatekeeper Hearth cannot run offline, standing between the player and their own console. The sandbox is the protection.
- **Installing player engines as system extensions (`systemd-sysext`) on `/usr`**: merging an extension is privileged, and it would put unverified code beside the verified image.
- **Flatpak for player engines**: a second sandbox and a second runtime beside game units, for the same job.
- **Player engines outside developer mode**: unreviewed code would run by default.

## Consequences
- **Nothing online is built now.** Statements that "the console is offline" in [lifecycle.md](../design/lifecycle.md#update) and [content.md](../design/content.md#system) stay true until the first online feature. That feature's ADR rewrites them as "works without a network".
- **`hearth-games` changes now.** The sandbox hides `/var/lib/hearth` from every game unit, and its systemd check proves that another game's save and the library database are unreadable. The Sandbox table of the engine manifest, which today claims that a game reaches no user file but its content and saves, is corrected in the same pull request. This is the only part of this record that applies before player engines exist.
- **`hearth-games` changes with player engines:**
  - a second engines directory, read only in developer mode;
  - `{engine_dir}` and `{engine_data}`;
  - `control = "none"` with `catatonit` in the image;
  - `network`;
  - `LogExtraFields=` and `HEARTH_CONTROL`;
  - system ids that are no longer a closed enum: known systems plus declared ones.

  The engine manifest documents each key, in a section for player engines, when it is implemented.
- **The shell gains** a developer mode setting, its pages and the engine choice in its settings, and later an on-screen keyboard. Their design belongs to the design documents.
- **The library already keeps games it cannot run.** It leaves untouched the rows whose system the running version does not know ([0018](0018-game-library.md)), so the games of an unloaded player engine are kept without new rules.

## What would change it
- A store or service that offers no offline path for something players need: it would require an explicit exception, recorded in its own ADR.
- Evidence that player engines need a capability the sandbox withholds, such as a USB device for a peripheral: it would be decided capability by capability, never by weakening the sandbox as a whole.
- A legal opinion that the generic file import is itself a means of circumvention: it would remove the import.
