# Remote play

What a console and a device that shows its game tell each other
([ADR 0092](../docs/adr/0092-play-on-another-screen.md)). The device is a
browser with a page of the console, or another Hearth. `crates/hearth-stream`
speaks for both ends of Hearth; the page of a browser speaks for itself.

The two ends may be of different releases. The version is in the name of the
protocol of the channels, `hearth-play-1`: any change of what follows is
another name, and an end that does not know the name says goodbye with the
reason 6.

## The session

One WebRTC session per device, made with one offer and one answer.

- **Exchange**: the device offers, the console answers. How the two texts
  travel is not said here. Each end knows the SHA-256 of the other's
  certificate from the pairing, and accepts no other, whatever the exchange
  says. Half an exchange has at most 65,536 bytes.
- **Addresses**: UDP between addresses of the same network, without a server.
  The console is an ICE lite agent and names its addresses in the answer; the
  device looks for it. A browser hides its address behind a name in `.local`:
  the console does not resolve it, as it learns the address from the first
  datagram that has the password of the exchange. The offer may thus leave at
  once, without candidates.
- **Picture**: one track that the device receives. H.264 in the constrained
  baseline profile with packetization mode 1; between two Hearths also HEVC
  and AV1. Lost packets are asked for again (NACK, RTX), and a whole picture
  with PLI. The rate follows the link (transport-wide congestion control).
- **Sound**: one track that the device receives. Opus, 48 kHz, two channels,
  with in-band FEC. The picture and the sound are of two streams, so that
  neither waits for the other.
- **Channels**: the device opens two, both of the protocol `hearth-play-1`. The
  console refuses a device that opens another, or that has not opened both
  after 10 s. The picture and the sound do not wait for them.

  | Label | Delivery | Holds |
  |---|---|---|
  | `controls` | unordered, `maxRetransmits: 0` | states, from the device only |
  | `words` | reliable, ordered | words, from both ends |

- **Silence**: an end that receives nothing at all for 3 s takes the other for
  gone. A device that has not connected 10 s after the answer is not awaited
  any more.

## Messages

Each message is binary, of at most 64 bytes, and starts with its kind. Numbers
are big-endian, as a `DataView` writes them. A message of another kind, of
another length, or with a value that is not below, ends the session with the
goodbye 6; so do more than 200 words in a second. More than 2,000 states in a
second are not read.

Controllers have a number from 0 to 3, which the device chooses.

### States

A state says all that is held, so that one that is lost is made up for by the
next. The device sends one when anything changes, at most every 4 ms for each
controller, repeats it every 20 ms for 100 ms, and then every 250 ms for as
long as the controller is connected or the page is shown. While the channel
still holds what was sent before (`bufferedAmount`), it sends none: the newest
state is all that counts.

Each controller, and the fingers, count their messages from 1 for the whole
session. The console ignores a message whose number is not above the last one,
and the state of a controller that is not connected. Without a message for 1 s,
nothing is held any more.

**1: a controller**, 18 bytes

| Offset | Type | Value |
|---|---|---|
| 0 | u8 | 1 |
| 1 | u8 | the controller |
| 2 | u32 | the number of the message |
| 6 | u16 | the buttons that are down |
| 8, 10 | i16 | the left stick, positive to the right and down |
| 12, 14 | i16 | the right stick |
| 16, 17 | u8 | the left and the right trigger, 255 when fully pressed |

The buttons are bits, in the terms of [engine-input.md](engine-input.md): by
their place, never by their label. Bits 14 and 15 are 0.

| Bit | Button | Index in the `standard` mapping of a browser |
|---|---|---|
| 0 | `BTN_SOUTH` | 0 |
| 1 | `BTN_EAST` | 1 |
| 2 | the left one, `BTN_NORTH` but on Sony's | 2 |
| 3 | the top one, `BTN_WEST` but on Sony's | 3 |
| 4, 5 | `BTN_TL`, `BTN_TR` | 4, 5 |
| 6, 7 | `BTN_SELECT`, `BTN_START` | 8, 9 |
| 8, 9 | `BTN_THUMBL`, `BTN_THUMBR` | 10, 11 |
| 10, 11 | up, down | 12, 13 |
| 12, 13 | left, right | 14, 15 |

Indices 6 and 7 are the triggers. HOME, 16, is a word.

**2: the fingers on the picture**, 6 bytes and 5 for each finger

| Offset | Type | Value |
|---|---|---|
| 0 | u8 | 2 |
| 1 | u8 | how many fingers follow, at most 10 |
| 2 | u32 | the number of the message |
| 6 + 5n | u8 | the finger, from 0 to 9: the same for as long as it is down |
| 7 + 5n | u16 | from the left edge of the picture, 0, to the right one, 65535 |
| 9 + 5n | u16 | from the top edge to the bottom one |

### Words

| Bytes | From | Meaning |
|---|---|---|
| `1, controller, family, vibrates` | device | A controller is connected. Family: 0 unknown, 1 Xbox, 2 PlayStation, 3 Nintendo. Vibrates: 0 or 1. Its number must be free. |
| `2, controller` | device | It is gone. |
| `3, controller, down` | device | HOME went down (1) or up (0), on a controller or on the device itself (255). |
| `4` | both | From the device, asks for a pause; from the console, the game is paused. |
| `5` | both | The same to go on. |
| `6, controller, u16, u16` | console | The strong and the weak motor of `FF_RUMBLE`, until the next one. |
| `7, weak` | console | The link is too weak for the picture (1), or no longer (0). The picture stops meanwhile, and the sound goes on. |
| `8, reason` | both | Goodbye. The connection closes after it. |
| `9` | both | Nothing but that this end is there: every second. |

| Reason | Meaning |
|---|---|
| 0 | the player left |
| 1 | the game was closed |
| 2 | the game failed |
| 3 | the console sleeps or turns off |
| 4 | the device was removed from those that may play |
| 5 | the console shows the game elsewhere, or has no place left |
| 6 | the other end was not understood |

## A page

`crates/hearth-stream/tests/browser/page.html` is the least that works. What a
browser does not do by itself:

- Offer with `bundlePolicy: "max-bundle"`, send the offer as soon as
  `setLocalDescription` is done, and never wait for the end of the gathering:
  Chromium may not announce it.
- Add `stereo=1` to the `fmtp` line of Opus in the offer, before
  `setLocalDescription`. Without it Chromium mixes both channels into one.
- Set `receiver.jitterBufferTarget = 0` on both receivers, or
  `playoutDelayHint = 0` in a browser that has only that. The console also asks
  for it with each picture (the RTP extension `playout-delay`), which Chromium
  follows.
- Give each track a `MediaStream` and an element of its own.
- Set `binaryType = "arraybuffer"`, and send nothing on `controls` while its
  `bufferedAmount` is not 0.
- Say goodbye on `pagehide`, and send a state with nothing held when the page
  loses the focus or is hidden.
- Take the console for gone after 3 s without a word: `9` comes each second.
- Keep the certificate that the pairing knows
  (`RTCPeerConnection.generateCertificate` with ECDSA P-256, in IndexedDB).

This was tried with Chromium 159 on Linux. Safari and Firefox are unverified.
