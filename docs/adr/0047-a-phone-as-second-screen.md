# 0047: A phone, a tablet or a laptop as the second screen

Status: accepted (2026-12-24), to be delivered after the beta, as "Companion screen", amended by [0053](0053-catalogues-for-every-player.md) (a phone can send the address of a catalogue) and by [0070](0070-one-home-of-paired-devices.md) (its devices are shown with those of the home), amended (2026-12-25: the two screens of a game trade places). Amends [0020](0020-offline-first-and-player-engines.md) (one service listens on the network), [0026](0026-display-switching-without-dialogs.md) (where screen 1 of a game goes, and displays that are never primary), [0023](0023-controllers-in-the-shell-protocol.md) (who is player 1) and [0008](0008-no-in-house-privileged-code.md) (a second use of Wayland between processes)

## Context
Games of two screens are played on one display side by side, or on two ([multi-screen.md](../design/multi-screen.md)). A console in a dock often has one display, the television, and no touch screen in reach. Its player usually has one in a pocket.

The project owner wants a phone, a tablet or a laptop to show the lower screen, with its touch, and to serve as a controller or not: the television can be played with a controller connected to the console, or with the buttons of the device. The two screens of a game should also trade places when the player wants it (2026-12-25): the first version of this record always gave the device the lower one.

A prototype was written and tried first, outside the product. The upper screen of a DS game stayed on the console's display; the lower one, 1024x768, was shown and touched in a browser on the same machine. "What the prototype showed" gives its results.

## Decision
**A device shows one more display, with a touch screen.** The compositor calls it a remote display. Games and engines do not change: they already put their second screen on another output and read touches from Wayland.

**A program of its own sends the pictures.** It asks the compositor for the display, gets its pictures, encodes them in H.264 and sends them over WebRTC. The touches come back the same way.
- It talks to the compositor through a private Wayland protocol on a socket of its own, which offers nothing else: create a display, capture the next picture, touch. 0008 keeps Wayland for the compositor and the shell, and D-Bus for the rest; pictures in shared buffers are what Wayland is for.
- The shell starts and stops it through systemd, and keeps the setting and the list of devices in its own settings. The service receives that list and answers over D-Bus, as the game host does.
- It is the one part that faces the network, so it is a sandboxed unit that sees no game, save, setting or other client. The compositor and the shell never open a network socket.
- WebRTC gives encryption, the repair of lost packets and a player in every browser. An application written for the device can use it too.

**A web page first, applications after.** The console serves the page, so a phone needs no installation and no access to the internet. Applications come later, for what a browser refuses to a page served without a certificate: keeping the screen on, and controllers in Firefox.

**Only games are shown there.** A remote display gets one screen of a two-screen game, screen 1 unless the player [swapped them](#swapping-the-two-screens), and black the rest of the time. It never shows the interface, so its touches cannot reach Settings.
- It is never the primary output, and it does not count as the display that must always be on.
- It is not an external display for the modes of 0026: connecting a phone does not change what the television or the built-in panel shows. While it is there, the game is on the primary output and on it. In the mode Both, the built-in panel then does what it does beside a game of one screen.
- One device at a time shows the second screen. The display has the shape of the device's screen and 1280 pixels at most on its longest side, which is more than any of these games has.

**A device that leaves is a display unplugged.** Its screen of the game, whichever it was, returns where 0026 puts it, on the other output if there is one and else beside the first, with no pause and no dialog. A device that says nothing for 3 seconds has left. If it was also a player's controller, the usual pause for a lost controller applies.

**Nothing listens until the player adds a device.** This amends 0020, whose rule stays for every other service.
- "Second screen" in Settings shows a QR code, which holds the address of the page and a code of six digits, and the code itself. The service runs only once a device was added, or while that page of Settings is open, and only with the setting on and a network connected.
- It listens on the addresses of the home network, and refuses a sender outside the subnet of the interface it arrives on. It needs no server elsewhere: a console and a phone on a network without the internet play together.
- **A device is known by a key that never leaves it.** The browser makes the key and certificate that WebRTC encrypts with, and keeps them; the console keeps the fingerprint and accepts no other. Nothing that travels can be copied and used again. A browser gives such a certificate a year at most: the device is then added again. It also keeps it for the address of the page: a console that gets another address from the router is a new one for the browser, and the device is added again too.
- **The code adds one device, once**, while the page of Settings is open. It is in the fragment of the address, which a browser does not send. The page sends it once, with the fingerprint, and that request uses it up. Five wrong codes end it, and a new one is shown when the player asks for it.
- **Requests from elsewhere are refused.** The service checks the names in `Host` and `Origin`, so that a website open on the phone cannot speak to the console in its place. A game whose engine has the network can reach the service too, which 0020 excluded by having nothing listen: the key of the device, and the code while one is being added, are what stop it. The address filter of its unit does not: it knows no ports, and leaves the addresses of the console itself in reach.
- **What remains.** The page itself travels without encryption, as no authority certifies a console in a home. Someone who only listens sees the code, too late to use it, and none of the pictures and touches. Someone who controls the network while a device is added or used could change the page and act in the place of the device. They would get the second screen of a game. An application takes the fingerprint of the console from the QR code and is not open to this.

**Controllers come as a second step**, after the picture and the touch. The buttons of the device, or of a controller connected to it, become a controller of the console through InputPlumber, which owns them all ([0009](0009-inputplumber-and-standard-hardware-knowledge.md)).
- A controller reaches the interface, HOME and Settings. The risk that remains above is not acceptable for that: from a web page, the buttons reach only the game in front, with HOME. From an application, they are those of any controller.
- The device that shows the touch screen is player 1 if it has buttons, unless the player chose an order. It takes the place when it connects or when the two-screen game is about to start, with `set_player_order`, never during a game, as the change stops the controllers for a moment (0023).

### Swapping the two screens
**"Swap screens", in quick access, makes the two screens of the game trade places.** The row shows while a two-screen game is in front, wherever its screens are: on the console and a device, on two displays of the console, or both on one display, where the layout says how they share it and the swap which is first.

- **It acts at once and the menu stays open**, so the player sees the result on both displays and can go back with the same button. Quick access does not pause a game ([0038](0038-home-goes-home.md)), and neither does the swap: the compositor exchanges the places of the two windows, each shows its last frame at its new place, scaled, until the game draws one of the new size, as in every change of output.
- **No touch goes to the wrong screen.** The menu already takes every touch back from the game while it is open, on every display. No finger is therefore on the game when the screens move; one that was down counts again once it is lifted and put down.
- **Touch follows the screen of the game, not the display.** A finger on the device touches the game while the device shows the touch screen; on the other screen it does nothing, as on the console the game was made for. When the touch screen is on a display that feels no finger, such as a television, the controller moves the stylus of [engine input](../../protocols/engine-input.md), as in every game played without a touch screen. By the rules there, a console with a C-stick keeps the right stick, and the stylus only borrows it. That stylus belongs to the first player today, who may be the one holding the device. It will answer any controller: these consoles have one player, so the others have nothing else to do in the game.
- **Nothing else moves.** The sound stays with the primary output, the interface too, and the order of the players does not change. At the next start, a device that shows the other screen is not made player 1.
- **The game keeps the pace of the primary output**, whichever screen is there. The game host paces itself on screen 0 today, so it would follow the device once swapped, stall for as long as a silent one is waited for, and stop when a layout hides that screen. It has to follow the screen that the primary output shows.
- **It is remembered for each game**, once for when the game has two displays and once for when it has one, with the layout. Which screen matters depends on the game, not on the device. The shell keeps it by game id in the console's settings, as it does the buttons of a game ([0034](0034-button-layouts-of-games.md)), and sends both arrangements before the game's first window: the compositor applies the one that fits the displays present, without waiting for the shell. So a device that leaves gives the game back its places on one display, both screens in view unless the player chose otherwise there, and a device that returns finds the screen it had.
- **It knows screens, not consoles.** The compositor exchanges screen 0 and screen 1 of [`hearth-game-v1`](../../protocols/wayland/hearth-game-v1.xml), whatever engine draws them, so a later game of two screens gets it with nothing to add but the pace above.
- **There is no combination of buttons for it.** No game of two screens has one in Hearth today: the engines' own are off, as the consoles had none and a game may use every button.

## What the prototype showed
On a cloud machine of 4 cores without a GPU, which also ran the browser, with 60 touches sent by the browser's debugging protocol. Medians, with the 95th percentile in brackets.

| From the touch event in the page | Milliseconds |
|---|---|
| to a script of the page reading the answer in the video | 78 (104) |
| of which in the console: the game answers, its picture is composed and encoded | 46 (54) |
| of which added by the way there and back, and by the browser | 32 (59) |

- **The goal is 50 ms at most added by the device, on a home's Wi-Fi.** The median is under it here, the slowest touches are not. These figures leave out the Wi-Fi, the touch panel and the refresh of the device's display. They include a browser that drew without a GPU: the console sent about 55 pictures a second, it showed 44. A real phone on real Wi-Fi remains to be measured before the feature is announced.
- **Encoding in software is enough for this size.** OpenH264 took 2 ms for the picture of the test game, flat colours. Alone on the same machine, on one core at 20 Mbit/s, with 240 frames of two moving test patterns of FFmpeg, it took 2 to 6 ms, and 9 ms for the slowest, from 1024x768 to 1280x800.
- **WebRTC notices a lost device too late.** With the browser killed and no limit of ours, the display was still there after 30 s, when the test stopped waiting. With the limit of 3 s it left after 3 s, and the game went on.
- **The key of a device can stay in the browser.** Chromium keeps the certificate across loads of a page served without encryption, where the usual cryptography of the web is not offered. Other browsers were not tried.
- **A remote display needs a kind of its own**, in the compositor and in `hearth_display_v1`. The prototype used an ordinary display, which by the rules in force can become the primary output, shows the interface and changes the display mode.
- **Not tried**: pairing, the sandbox of the unit, controllers, and pictures drawn by a GPU.

## Alternatives rejected
- **The game host sends its own picture**: each engine would need it, and Windows games have no game host.
- **PipeWire and a desktop portal**, as desktops share a screen: made to ask for consent for each session in a dialog, and it brings neither the display nor the touches.
- **Sunshine and Moonlight**: they stream a whole display and its control, which is a wider door than a second screen, and need an application on the device.
- **Miracast or Chromecast**: made to send a phone's picture to a television. A phone's browser cannot receive them.
- **JPEG pictures over a WebSocket**: simpler, but one lost packet holds every picture behind it, and it takes far more of the network.
- **Both screens on the device as well as on the console**: a picture shown twice, against 0026, and twice the encoding. Seeing the whole game on a device is what "Play on another screen" is for.
- **The device as a touch pad for a touch screen shown on the television**: the finger would not be on what it touches. The stylus of the controller does this already.
- **A swap for each device**: a phone and a tablet would put the same game in different places, and a new device would forget the choice.
- **An application first**: nobody can try the feature without installing something.

## Consequences
- New parts: a protocol, a program with its unit and a page in Settings. The image gains an H.264 encoder and a WebRTC library.
- **An exception to "GPU end to end"** ([AGENTS.md](../../AGENTS.md)): the software encoder reads each picture in memory, so the compositor copies it out of the GPU. It concerns the remote display alone; the console's own displays keep their path. The cost of this copy on a GPU is not measured. Encoding by the GPU, from the same buffer, removes it and saves power on a portable console; it can come later without changing the rest.
- The level 3 scenario that checks that nothing listens (0020) has more than one state. With no device added, nothing listens, except while that page of Settings is open. With one, a device that was not added, a game with the network and a website of another origin are refused.
- Level 2 can cover the whole path without a network or a browser, by a client of the protocol and one of WebRTC.
- The pairing and the listening rule serve "Play on another screen" as they are. "Local sync" and "Home service" pair consoles and servers, whose own programs can check each other: their ADRs reuse the code, the key and the refusal of others, not the web page.
- `hearth_shell_v1` gains a request for the places of the two screens, on one display and on two, the layout and the swap together, which also answers [open question 2](../design/README.md#open-questions) of the design. The layouts lose one value, since the swap chooses which screen "One screen" shows. The navigation graph gains the row with the code, and the descriptions of `hearth-game-v1` and of the stylus change with it.
- From a web page, the buttons of the device do not reach quick access: a swap then needs a controller of the console, or an application on the device.
- Level 2 covers the swap on one and two displays, a finger down as the menu opens, a remote display that falls silent or leaves while it shows screen 0, screen 0 hidden by a layout, and the stylus moved by the second player.
- To settle before delivery: whether H.264 can be distributed in the image under its patents, for which VP8 is the fallback that every browser plays.

## What would change it
- A delay above 50 ms on ordinary Wi-Fi with real phones: the web page would give way to applications, which control their own buffer.
- Browsers that refuse WebRTC to pages of the local network.
