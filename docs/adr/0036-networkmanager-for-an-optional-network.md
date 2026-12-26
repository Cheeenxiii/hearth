# 0036: NetworkManager for a network that stays optional

Status: accepted (2026-12-22), amended (2026-12-23: a plugged cable connects by itself; 2026-12-24: the network's time, and by [0049](0049-updates-over-the-network.md): the connected console looks for updates; 2026-12-26: a cable without a server), also by [0052](0052-hearths-own-apps.md) (the search for updates of apps), makes the choice that [0020](0020-offline-first-and-player-engines.md) left to the first online feature.

## Context
"Network and wireless" brings Wi-Fi to Settings. Record 0020 sets the frame: the network is off until the player sets it up, nothing depends on it, waits for it or speaks of its absence, and the shell drives the stack over D-Bus with polkit, without privileged code of Hearth's ([0008](0008-no-in-house-privileged-code.md)). It named two candidates: NetworkManager, and iwd with systemd-networkd.

## Decision
**NetworkManager, with wpa_supplicant.**

- One D-Bus interface covers Wi-Fi and cable, saved networks, addresses and the reason of a failure. Its actions are authorized by polkit, so one rule for the player's session is enough.
- wpa_supplicant is NetworkManager's default and best tested Wi-Fi backend. SteamOS moved its new installations [to it in its 3.9 preview](https://gamingonlinux.com/2026/08/steamos-3-9-0-preview-brings-major-updates-to-desktop-mode-linux-kernel-wifi-and-more), after years with iwd.

**Wi-Fi off, cable on by default, in the image's configuration.** Wi-Fi starts disabled, as it needs a network and a password. A plugged cable connects by itself, as on every console: plugging it in is the request. The image holds the one wired profile, under `/usr/lib/NetworkManager/system-connections`, and the wired toggle is its presence. Turning it off deletes the profile, which NetworkManager records in `/etc`, so it stays off across restarts and updates; turning it on writes the same profile there. Being connected downloads nothing and asks nothing outside by itself, beyond an address, whether an update is out unless the player turned that off ([0049](0049-updates-over-the-network.md)) and, once the console follows it, the network's time ([0020](0020-offline-first-and-player-engines.md)). NetworkManager's connectivity check, which the distribution points at its own server, is off. systemd-resolved answers nothing on the local network.

**A cable between two consoles.** Nobody gives addresses there. NetworkManager gives up after three minutes, and takes back the link-local IPv6 address with the rest. The image has it ask for as long as the cable is in, with a link-local IPv4 address until a server answers, so that two consoles find each other ([0070](0070-one-home-of-paired-devices.md)) and a router that starts late is still followed. The connection then stays "connecting", since it leads nowhere else. Verified in two virtual machines with NetworkManager 1.58.1.

**Started by the shell, not by the boot.** No boot target wants the network services: the shell asks the bus for NetworkManager, which asks for systemd-resolved. The packages start neither this way: the image adds the bus activation file of NetworkManager and the alias that systemd-resolved's names. Both are ordered before `network.target`, for which logins wait, so a service that hangs at boot would hold the first screen.

**The network's time, from a public server open to products.** The shell has systemd-timesyncd run while the console is connected, as no boot target wants it either. It asks `time.cloudflare.com`, which is [free for anyone to use](https://developers.cloudflare.com/time-services/ntp/). The distribution's servers are for its own systems, and the NTP Pool [asks each product for a zone of its own](https://www.ntppool.org/vendors), which the project can request once it has users.

**The services hold the state.** Saved networks, their passwords and whether Wi-Fi is on belong to NetworkManager, on the state partition, in files that only root reads; a factory reset erases them. The polkit rule covers these connections, so the processes of the player's session can read a password through NetworkManager; games cannot, as their sandbox does not reach the system bus. The shell stores none of it.

**A crate for both radios.** `hearth-wireless` holds the clients of BlueZ and NetworkManager, without Qt, so that the same code runs in the shell and in a program that checks it in a virtual machine against the real services.

- A network is added as a volatile connection and saved once it works, so a wrong password never leaves a known network behind.
- The console registers no secret agent. NetworkManager then reports a refused password at once, and nothing asks for one outside a join.

**Proof without radios.** The kernel's `mac80211_hwsim` gives two Wi-Fi radios that hear each other; one runs an access point in a network namespace. A Bluetooth adapter is emulated on the host with [Bumble](https://google.github.io/bumble/) and reaches the guest behind a USB serial converter, with a gamepad and headphones in its range. Neither shows range, interference or a driver's faults, which stay in the list of what only real hardware proves.

## Alternatives rejected
- iwd with systemd-networkd: smaller, and it reconnects faster after sleep, but it takes two interfaces for one page, and iwd has no polkit. NetworkManager can use iwd later without a change in the shell.
- NetworkManager with iwd: NetworkManager still calls this backend experimental.
- A wired connection that stays off until the player turns it on in Settings, the first choice of this record: no console does it, and a cable that does nothing looks like a fault.
- NetworkManager's automatic wired profiles: one for each port, named and recorded by NetworkManager, where Settings has one toggle.

## Consequences
- The first controller pairs by itself while the console has none. A device counts as a gamepad only after its press, but someone within range who presses it at that moment controls the console: the price of a console set up without a cable.
- The image grows by the Wi-Fi and Bluetooth firmware of the common makers, about 200 MB before compression, and by about 30 MB of programs. The slot size of [0027](0027-verified-system-in-two-slots.md) is not at stake.
- The console does not say when a network leads nowhere or waits for a sign-in page.
- How the console learns its country, which decides the radio channels it may use, is open; until then the most restrictive rules apply, relaxed by what the access points announce.

## What would change it
NetworkManager declaring its iwd backend stable, with a measured gain after sleep: a change of configuration.
