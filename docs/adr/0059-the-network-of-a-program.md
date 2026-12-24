# 0059: The network of a program is its own, joined to the console's by pasta

Status: accepted (2026-12-24). Amends [0020](0020-offline-first-and-player-engines.md) (how an engine has a network) and [0041](0041-recipes.md) (what `network` waited for)

## Context
A recipe can say that its program has a network ([0041](0041-recipes.md)). For that, [0020](0020-offline-first-and-player-engines.md) lifted `PrivateNetwork=` from the unit, and kept the console's own services out of its reach with `IPAddressDeny=`. It left to prove that a user manager can apply this filter.

It cannot: systemd attaches the filter as a BPF program, which only the system manager may do, and a user manager starts the unit without it. Hearth's session is a user manager. In the console's network without a filter, a program would reach every service on a loopback address or an abstract Unix socket, today and in any later version.

## Decision
**A program with `network` keeps a network of its own**, as any game has. `PrivateNetwork=` stays. [pasta](https://passt.top/), which containers without privileges use, joins it to the console's: it makes an interface in the program's network, and opens an ordinary socket of the console for each connection that the program makes.

**What the program reaches**: the internet and the home network, where the player's media server is. The console is on that network too: what it offers there, a program can reach as any device of the home can. 0020 accepted this, and [0047](0047-a-phone-as-second-screen.md), the only service that will listen there, asks every device for its key.

**What it does not reach:**
- the loopback addresses of the console, and its abstract Unix sockets;
- the devices that announce themselves by multicast, which pasta does not carry.

Nobody reaches what the program listens on, neither the console nor the home network.

**Names** are resolved by the console: pasta sends what the program asks at 169.254.1.1 to systemd-resolved, and `resolv.conf` names that address in the program's sandbox.

**A small service starts pasta**, `hearth-app-network`, one for each connection to its socket. pasta must run outside the sandbox, and enter the network of the engine once this exists.
- The engine connects before it starts the program, and waits for the answer, 5 s at most. The program starts once its network is ready, or without one if that fails.
- The service learns which process asks from the kernel, not from what the engine says.
- The network lasts as long as the connection, which ends with the engine.
- The socket is in the sandbox only if the recipe has `network`.

A program that starts on a console without a network has its interface already, and its connections work once the console has a network.

## Alternatives rejected
- **The console's network without a filter**: a service that means to listen for the console alone, on a loopback address or an abstract socket, would be open to every app.
- **A filter applied by the system manager** on the whole session: it would also stop the local address of a game's own network, through which Windows programs talk to each other, and it does not hide abstract sockets.
- **Rules of nftables for the units of apps**: they need a privileged service that follows each unit, against [0008](0008-no-in-house-privileged-code.md).

## Consequences
- The image gains the package `passt`, for x86-64 as the engine.
- Tried with the version of the image, outside it: a page on the internet, a question to the resolver, and no answer from the loopback addresses of the console. The network was ready in less than 20 ms.
- To prove in a virtual machine: the same from the sandbox of an app, and a console that gets its network after the app has started.
- When the console changes network, the program's interface keeps the address of the first. New connections go through the new network.

## What would change it
- An app that must find devices on the home network, such as a media server that only announces itself.
- A program that others must reach, such as a game that hosts a match.
- systemd giving user managers its filter: pasta would still hide more.
