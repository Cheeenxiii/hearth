# 0066: The games of a computer are played by an engine of Hearth

Status: accepted (2026-12-25). Only `hearth-computer` is built, with the reception, the decoding and the drawing of the picture, and nothing starts them yet. Unverified: a GPU that decodes, what is drawn from its own buffers, and the sound and the controllers of a stream. Amends [0038](0038-home-goes-home.md) (a game that home cannot freeze) and [0007](0007-games-as-transient-systemd-units.md) (closing a game is no longer only stopping its unit). Replaces, for this engine, the network that [0020](0020-offline-first-and-player-engines.md) gives. Follows [0051](0051-one-place-to-add-games-and-apps.md) for the page "Add" and [0048](0048-what-a-machine-can-run.md) for the size of the picture.

## Context
The milestone "Games of a computer" plays on the console a game that runs on the player's computer, over the local network, without the Internet. [#309](https://github.com/hearth-console/hearth/issues/309) chose the program on the computer, [Sunshine](https://github.com/LizardByte/Sunshine), the library that speaks its protocol, [moonlight-common-c](https://github.com/moonlight-stream/moonlight-common-c), and an engine of Hearth's own rather than Moonlight's application. It left open where each part runs, what HOME and "Close game" do, how the console finds the computer and wakes it, and what decodes the picture.

These were tried against the real Sunshine (build 2026.1225 for Ubuntu), with a virtual display and its software encoder, on one machine: see [What was tried](#what-was-tried).

## Decision

### Two programs
| Program | Does | Runs |
|---|---|---|
| `hearth-computer` | Finds the computers, pairs, lists the games and their covers, wakes a computer, says what is open on it, closes it before another game starts | A short-lived unit in the console's network, started by the shell for one question |
| `hearth-remote` | Plays: receives the picture and the sound, sends the controllers | The engine of the system `remote`, in the unit of a game |

- **The shell opens no socket**, as in [0047](0047-a-phone-as-second-screen.md). What reads the answers of another machine is a program that can only crash itself, sees no game and no save, and writes only what the shell then checks.
- **The engine keeps a network of its own**, as every game has, and [pasta](https://passt.top/) joins it to the console's: it opens an ordinary socket of the console for each connection of the engine, which so reaches no loopback address and no abstract socket of the console. [0020](0020-offline-first-and-player-engines.md) would lift `PrivateNetwork=` instead and rely on `IPAddressDeny=`, which a user manager cannot apply: only the system manager may attach that filter. The programs of recipes meet the same limit, and the two share what starts pasta. pasta carries neither multicast nor broadcast, so finding and waking belong to the other program.
- **It has no microphone**: it gets its network only once its sound socket is limited to playing, the condition of [0041](0041-recipes.md) for recipes.
- **The console offers nothing on the network**: both programs only open connections and ask questions.

### A paired computer
- **It is a directory**, `/var/lib/hearth/computers/<id>/`, which the library owns: the name of the computer, its certificate, its last address, its hardware address, and a key made for it alone. Removing the computer deletes the directory, and with it the key. The unit of a game sees that of its own computer, read-only.
- **The computer is known by its certificate**, never by its name or address. One that answers with another is refused. It may have taken the address of the paired one, which is then looked for and woken; if that finds nothing, the computer has to be paired again.
- **Pairing**: the console shows four digits, and the player types them in the page of Sunshine on the computer. The digits are the only secret, so the console makes new ones each time, and an attempt lasts while the page is open, for the five minutes that Sunshine gives it at most; then the console shows new digits. Each attempt has an id of its own: Sunshine keeps an interrupted one for minutes, and refuses a second with the same id.
- **Finding**: one multicast DNS question, repeated for four seconds and sent from an ordinary port, while the page that adds a computer is open or when a paired one no longer answers at its last address. Nothing listens on the port of multicast DNS. When a network blocks it, the player types the address that Sunshine's computer shows, with the on-screen keyboard.
- **The computer is set up at the computer**: installing Sunshine, its name and password, the four digits and a name for the console. This joins the exceptions of [the controller is enough](../design/experience.md#principles), as preparing a USB drive did. Everything else is done from the console.

### A game of a computer
- **It is an entry of the library**, of the system `remote`. Its content is a small file that names the computer, the game's number there and its title. Its cover is the one that the computer gives.
- **The number follows the title and the cover**, so it changes when the player changes the cover on the computer. A number that is gone is looked for again by its title, if one game alone has it. Otherwise the page of the game says that the computer no longer offers it.
- **It has no save here.** The details say on which computer it runs, and nothing of saves.
- **The player picks from everything that the computer lists**, its desktop included, which Sunshine puts there and which is of little use without a mouse. Nothing is picked beforehand.

### Starting
`hearth-computer` asks first, and the answer decides what the player sees:

| The computer | The console |
|---|---|
| Has nothing open, or this game | Starts the engine, which opens the game or goes back to it |
| Has another game open | Asks whether to close it, with its title and the warning on progress |
| Does not answer | Sends the packet that wakes it, if its hardware address is known, and says "Waking <computer>" for up to a minute; then says that it is off or not on this network |
| No longer knows the console | Says so, and leads to the pairing |
| Cannot show or start the game | "<computer> can't show games right now. Check that its screen is on and that you are signed in to it.", or that the game did not start there |

### HOME, "Close game" and the end
- **HOME leaves the picture, and the game goes on.** `Pause()` ends the stream, and the unit is frozen like any other. On return, `Resume()` opens a new stream, over the last picture until the first new one. If the computer has no game open any more, the player is home, with a notice that it was closed there; if it has another one, the table above applies. The tile says "Open on <computer>" where others say "Paused", and the shell says once, the first time, that the game goes on there.
- **The controllers leave first.** Sunshine keeps those of a stream that ends while its game is open, so `Pause()` removes each one, then ends the stream. Many games open their own pause when their controller disappears (unverified, as is the removal).
- **"Close game" ends it on the computer**, after the usual question. For this `org.hearth.Game1` gains a method, `Quit()`, which the shell calls before it stops the unit, for 5 s at most. Every other engine returns at once. The engine asks the computer first which game is open, since the request to close names none, and closes nothing else than its own. When the computer does not answer, the player is home, and a notice says that the game may still be open there.
- **Anything else that stops the unit leaves the game open**: the console going to sleep or powered off, a restart of the session, a crash. The progress of a game on another machine is not lost because this one stopped. The next start finds it, by the table above. The warnings of the power menu say so: "<title> stays open on <computer>."
- **A game that ends by itself** ends the stream, and the engine exits with status 0: the player is home, as with any game. When a launcher starts the game and leaves, Sunshine no longer follows it: the stream goes on after the game has ended, and "Close game" ends the stream, but perhaps not the game. The list that the preparation tool writes has to start games in a way that Sunshine can follow.
- **A stream that breaks** is opened again for 10 s, over the last picture. Then the player is home, with a notice that names the computer. The game is still open there.

### The picture
- **Decoded by the GPU**, through VA-API, and drawn by the engine from the decoder's own buffers, without a copy in memory. The engine draws, rather than the compositor, because it knows the colours of the stream.
- **libavcodec decodes**, from a build of Hearth's own that holds only the three decoders, H.264, HEVC and AV1, and VA-API. Arch's package brings an encoder, a demuxer and a filter for everything, with their libraries.
- **The first of AV1, HEVC and H.264 that both sides do in hardware** is used. A console whose GPU decodes none of them does H.264 on its processor, at 1280x720. The virtual machines of the tests are such consoles.
- **Shown as it comes.** The newest whole picture is drawn at the next refresh, and a late one is dropped. Nothing is kept ahead to smooth the rate: the delay from a button to the picture matters more.
- **Size and rate** are those of the display, up to 60 pictures a second at first, within what the decoder says it can do. The computer scales the game to that size. The bit rate starts at an estimate for the size, then follows what the network carried without loss, by the rules of 0048: a change waits until the picture is not seen, at the next start or the return from home. There is no setting.

### Sound and controllers
- **Stereo sound**, in Opus, through the same path as that of `hearth-emu`. The computer is silent meanwhile, which is Sunshine's own choice when a stream asks for it.
- **Every controller of the console is one on the computer**, in the order of the players, up to 16. It is announced with its family, so that the game shows the right buttons where the computer can imitate it. Vibration comes back to the right one, under the setting "Vibration".
- **HOME and quick access never reach the computer.** Keyboard, mouse and touch are not sent.

### The code
`moonlight-common-c` and libavcodec are built from pinned sources as the cores are ([0022](0022-libretro-cores.md)), with their notices ([0039](0039-licence-notices-from-the-build.md)). A crate, `hearth-gamestream`, holds the protocol for both programs: the calls to the library, the requests over HTTP and the question of multicast DNS. The library brings the steps of the pairing, so Hearth writes no cryptography. libcurl, already in the image, carries the requests: it can present the console's key and accept one certificate alone. Another, `hearth-decoder`, calls libavcodec, and asks libva what the GPU decodes and up to which size.

### What remains
- **The picture can be read on the home network.** The engine asks to encrypt all that the computer offers to encrypt. What the controllers send always is, and the sound is. By default Sunshine does not offer it for the picture between two machines of one network, for speed; its settings can demand it.
- **Four digits protect the pairing.** Someone who controls the network at that moment and tries them all could take the place of one of the two. Afterwards, only the two certificates count.

## What was tried
On one machine, so without a real network, with a picture of 1280x720 at 60 a second, encoded and received on its processor:

| | |
|---|---|
| Pairing, list of games | Work, with the steps of the library and curl |
| From "launch" to the first picture | 0.3 s, for a program that opens at once |
| Pictures received in 5 s | 300 to 302 |
| Time that Sunshine reports for each picture | 7 to 10 ms |
| Leaving without closing | The game stays open; going back gives a picture 0.13 s later |
| Asking for a game while another is open | Refused by Sunshine |
| Closing from the console | The program is ended on the computer |
| A program that ends by itself | The stream ends, and says that it is the intended end |
| One multicast DNS question from an ordinary port | Avahi answers with the name, the address and the port |
| Sound | Received |

Not tried: a Windows computer, controllers, a GPU, a second machine, and the engine's own network in place of the console's.

## On a Windows computer
Sunshine gives a game its controllers through a driver. ViGEmBus, free, imitates an Xbox 360 or a DualShock 4 controller, and [is no longer maintained](https://docs.lizardbyte.dev/projects/sunshine/latest/md_docs_2configuration.html). Its successor, Virtual HID Broker, asks for a paid licence. Hearth needs only the first, and its help names no paid program. If a version of Windows refuses ViGEmBus one day, this feature loses its controllers there. Linux needs no driver.

## Alternatives rejected
- **One program for everything**: the engine is in the sandbox of a game, from which it cannot find or wake a computer.
- **A service that stays**, watching which computers are on: a process and traffic for what is asked a few times a day.
- **The multicast DNS of systemd-resolved**: it opens the port of multicast DNS on the console for as long as it is on.
- **Freezing the game on the computer**: nothing in the protocol does it, and an online game would lose its server.
- **Closing the game whenever the engine stops**: a flat battery would cost the progress.
- **The compositor shows the decoder's buffers itself**: one step less, but the colours would depend on what each driver assumes.
- **GStreamer, or mpv's library**: more than a decoder, with buffers made for films.
- **Writing the protocol in Rust**: it has no specification but its programs, and Sunshine and this library change together.

## Consequences
- Exit statuses of an engine are added: the computer does not answer, no longer knows the console, or cannot show the game.
- The image gains the two libraries and `libva`, on both processors.
- Whether H.264, HEVC and AV1 can be decoded in the image under their patents is asked with "Companion screen" (0047) and settled before either is delivered. Mesa's drivers and PPSSPP already bring H.264 decoders. Sunshine can also send MPEG-2, whose patents have expired, but only once it is turned on in its settings.
- The scenario has a second virtual machine, a Linux computer with Sunshine and a test game that shows the buttons it receives.
- The decoder and the way it is presented serve "Play on another screen" too.

## What would change it
- A delay on ordinary Wi-Fi that makes games unpleasant while the computer is on a cable.
- Sunshine ending, or dropping its free way to give controllers on Windows.
- A network for the engine that loses or delays its packets: the engine would then need the console's own, with a filter from the system manager.
