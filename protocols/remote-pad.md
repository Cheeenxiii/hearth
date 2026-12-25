# Controllers of other devices

A game of this console can be played from another device: its player takes it
along to a phone, or a player on another Hearth joins it
([ADR 0092](../docs/adr/0092-play-on-another-screen.md)). The service that
receives the state of their controllers from the network hands each one to
`hearth-remote-pad`, which makes a gamepad of it that InputPlumber takes as it
takes a physical controller. A game cannot tell the difference: it reads the
virtual gamepads of [engine-input.md](engine-input.md), in player order.

Clients use the library `hearth_remote_pad` rather than these bytes.

## Who may create what

- Whoever opens `/dev/uinput` can type and point anywhere on the console, so
  neither the session, a game nor an app can. The service manager opens it, a
  file for each gamepad there can be (`OpenFile=`), for a program that runs as
  a user of its own, sees no device node and has no network. What the program
  makes of these files is a gamepad, never a keyboard or a pointer.
- The socket is `/run/hearth-remote-pad`, which only the session's user opens
  (mode `0600`). Games and apps have no `/run`.
- The program starts at the first connection and ends after 30 s without one.

## Transport

`AF_UNIX`, `SOCK_SEQPACKET`. One connection is one controller, from its first
message until the connection closes, however it closes: a client that crashes
leaves no gamepad behind, nor a button held. One packet is one message: a byte
for its type, then fields of a fixed size, little-endian. A packet that is not
exactly a message, or not the one expected, closes the connection.

There are eight gamepads; a ninth controller is refused.

From the client:

| Type | Message | Fields |
|---|---|---|
| 1 | Connect, first and only once | kind `u8`: 0 remote, 1 guest; labels `u8`: 0 unknown, 1 Xbox, 2 PlayStation, 3 Nintendo |
| 2 | State, everything the controller holds now | buttons `u16`; left x, left y, right x, right y `i16`; left trigger, right trigger `u8` |

From the program:

| Type | Message | Fields |
|---|---|---|
| 1 | Connected, the answer to Connect | input `u32`: the gamepad is `/sys/devices/virtual/input/input<n>`, which is also `hearth_controller_v1.device` |
| 2 | Refused, the other answer: no gamepad is left. The connection closes | |
| 3 | Vibration, when it changes | strong `u16`, weak `u16`; 0 is still |

A stick goes from -32767, left and up, to 32767; a trigger from 0 to 255. The
bits of the buttons, by position as in [engine-input.md](engine-input.md):

| Bit | Button | Bit | Button | Bit | Button |
|---|---|---|---|---|---|
| 0 | bottom (`BTN_SOUTH`) | 5 | right shoulder | 10 | right stick |
| 1 | right (`BTN_EAST`) | 6 | Select | 11 | up |
| 2 | left (`BTN_NORTH`) | 7 | Start | 12 | down |
| 3 | top (`BTN_WEST`) | 8 | HOME | 13 | left |
| 4 | left shoulder | 9 | left stick | 14 | right |

Bit 15 is of no button and is refused.

States are applied in order and none is skipped, so a press that lasts one
state reaches the game. A client whose network delivers late or twice sorts
that out before it sends. The program does not time a silent client out: only
the client knows whether its device is still there, and it closes the
connection when it is not.

The program keeps the time of effects, so a client only does what the last
Vibration says. It should still its motors when it hears nothing more from the
console.

## What a controller of another device may do

| | Remote | Guest |
|---|---|---|
| Whose | the player of this console, elsewhere | a player of another Hearth |
| Plays the game that has focus | yes | yes |
| HOME | leaves the game, by a short press however long it is held; nothing when no game has focus | none: the gamepad has no such button |
| Home, quick access, a dialog, Settings, pairing, the controller test | no | no |
| Player | first, from the moment it connects | after all others when no game runs; during one, the lowest free number |
| When it goes during a game | the game waits, as for any controller | the game goes on, without a word |

The compositor holds to this ([ADR 0011](../docs/adr/0011-input-focus-in-the-compositor.md)),
from the name InputPlumber's configuration gives the composite device, not from
what the client says of itself. The configuration matches the name of the
gamepad, "Hearth remote controller" or "Hearth guest controller", which the
program chooses. The kind is the client's word, and the client is the session's:
it says remote only for a device of the player's own.

- HOME comes back as a press and a release together, so quick access, which
  opens on a hold, stays with those in front of the console. HOME of a guest's
  own console is theirs and is not sent.
- A game taken along and left through HOME is resumed from the page of the
  device, by the service that shows it, not by its controller: a remote
  controller that could choose a tile could choose any.
- A remote controller takes the first place also during a game, for most games
  listen to the first player alone. The virtual gamepads are then created again
  in the new order, as when a player changes it in quick access; when the
  controller goes the others close up. How a native or Windows game takes
  this is unverified.

## What the gamepad says of itself

Bus `virtual`, vendor 0, product 0 to 3 for the labels; no vendor's id is
claimed. The hwdb gives the product its `HEARTH_BUTTON_LABELS`, which selects
the button layout of games ([ADR 0034](../docs/adr/0034-button-layouts-of-games.md))
as for a physical controller. A PlayStation controller is presented to games as
a DualSense, so that they show its buttons, the others as an Xbox 360
controller. Its touchpad, motion sensors, light and adaptive triggers do not
come along.

## Why this way

- **InputPlumber's D-Bus** (`SendEvent`, `SendButtonChord`): writes to the
  targets of a composite device that exists already, and is allowed by the
  same group that may create keyboards and grab devices.
- **uhid**: creates any HID device, a keyboard included, and needs a
  descriptor and a vendor's id for a driver to give it vibration.
- **D-Bus for these messages**, as other interfaces have
  ([ADR 0008](../docs/adr/0008-no-in-house-privileged-code.md)): a gamepad
  must go with its client and with nothing else, and a state is 13 bytes many
  times a second. A connection of its own gives the first by the kernel; a bus
  adds two copies and a second process to each.

## Verified

In a virtual machine of Ubuntu (Linux 6.8, systemd 255) with the unit, the rules
and the patched InputPlumber of the image: the sandbox and the files it is
given, buttons, sticks and triggers to InputPlumber's virtual gamepads and
vibration back from them, both kinds and the labels, eight at once and the ninth
refused, and the gamepad gone with its client. The compositor's rules: against
a fake InputPlumber, in its level 2 tests.

Unverified: all of it on the image, for which the scenario `other-devices`
exists and has not run, and on a real console; the delay it adds there.
