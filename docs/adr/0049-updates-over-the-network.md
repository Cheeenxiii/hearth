# 0049: Updates over the network come from the latest release, by the path of the USB drive

Status: accepted (2026-12-24), extends [0028](0028-updates-and-installation-by-systemd.md), amends [0036](0036-networkmanager-for-an-optional-network.md) (what a connection asks outside), carries out the network updates of [0020](0020-offline-first-and-player-engines.md), extended by [0060](0060-releases-signed-outside-ci.md) (what a release holds, for both processors)

## Context
"Network and wireless" brings updates over the network, beside the USB drive, which stays the reference path. Record 0020 asks for systemd-sysupdate with an HTTPS source and the same signed images; record 0036 has a console ask nothing outside by itself once it is connected. Hearth has no server of its own.

## Decision
**The source is the latest release of the repository on GitHub,** read at `https://github.com/hearth-console/hearth/releases/latest/download`. The address never changes and GitHub redirects it to the files of the newest release that is not a pre-release. A release holds the files that a player copies to a USB drive, `SHA256SUMS` and its signature included, so one build and one signature serve both paths.

**A component of systemd-sysupdate, `online`.** `sysupdate.online.d` holds the three transfers of record 0028, as links to them, and a drop-in that changes the address. What is written, in which order, with which checks, cannot differ between the two paths. The shell drives this target as it drives that of the drive, under the same policy of systemd's, with the same unit that frees the slot first. Nothing new runs with privileges.

**The signature is what is trusted, not the server.** A console takes only what the key in its image signed, as from a drive. TLS keeps others on the way from answering in the place of GitHub, with the signed list of an older release for instance. The authorities that vouch for servers are those of the running version: `/etc` links to its list, instead of the copy made at first boot, which would age.

**Looked for by the console itself, as other consoles do, and by System update.** While the switch "Look for updates" is on, a connected console looks once it has started or woken and then every day, or after a quarter of an hour if nothing answered. It only looks while home shows, so never during play. A small notice tells of a new version, once, on home; never of one that failed its trial, which System update still offers. Nothing is downloaded before the player accepts. The switch is on at first; the project owner asked for the switch, which can be off, and for the notice. With it off, only System update looks: it does each time it opens, if no drive offers an update. Without a network the stage is as it was: it does not speak of one.

The switch is named for updates in general, and one schedule in the shell's state says when to look: updates of installed apps can join it.

**A drive comes before the network.** An update on a drive needs no download, and the player has just plugged it in: it takes the place of the one online in the stage, and a look online under way gives way to it.

**A download that stops leaves the console unchanged and starts again from its beginning.** systemd-sysupdate writes straight to the slot that is not running and does not resume.

## Alternatives rejected
- A server of the project: one more thing to pay, keep running and secure, for files that GitHub already serves.
- A look only when the player opens System update: a console whose player never goes there stays on its first version. This is what the switch off does.
- A timer of systemd's with `systemd-sysupdate`: it would look during play, and the shell would have to learn what it found.
- The files of the newest tested snapshot of `main` ([0033](0033-main-is-the-unstable-line.md)): artifacts of a run need an account to be downloaded and are kept for seven days. A channel for tests can be another component once snapshots have versions of their own.
- One target whose address the shell changes: the transfers would have to be written at run time, with privileges.
- Updates that carry only what changed: worth it once the size of a download is a complaint. The whole system is about 1.9 GB today.

## Consequences
- Consoles find an update online once a first release is published, signed with the key in their image. That key is the project owner's and does not exist yet; until then GitHub has nothing to answer with, and the stage says that the console could not look.
- A file of a release must stay under 2 GiB on GitHub. With Proton in it, `/usr` is at 2.3 GB, so the partitions of an update are compressed: 1.7 GB ([0060](0060-releases-signed-outside-ci.md)).
- One release serves every processor: each file names its own, and one signed list covers them all ([0060](0060-releases-signed-outside-ci.md)).
- The address is part of each version: should the repository move, GitHub's redirects must hold until every console has a version with the new one.
- A console whose clock is far off refuses the certificate of the server, until the network sets it (issue 190).
- A console that is on and connected tells GitHub its address about once a day, which the switch prevents. The request names neither the console nor its version.
- The level 3 scenario `online-update` has a console with a cable and no drive tell of, download and start a new version, from the address above. A server of the harness answers for GitHub, with the same redirect; the guest adds its certificate to the authorities of the image, and the rest is what players have. GitHub itself is not reached.

## What would change it
GitHub's terms or limits no longer fitting: the address moves with a version of the system. A Varlink interface of systemd-sysupdate able to install, which both targets would take together (record 0028).
