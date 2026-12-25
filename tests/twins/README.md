# Hardware twins

A twin describes everything the guest software sees of one machine: its
identity (DMI, CPU), its screens, whether its panel is a touch screen and how
many controllers it has of its own. Twins are test data, not product code:
`cargo xtask vm --twin <name>` boots the image in QEMU as that machine.

Each `<name>.toml` file holds:

- `description`: the machine, in plain words.
- `cpu` (optional): the QEMU CPU model of the same vendor and core as the
  machine's. InputPlumber selects some machines by CPU vendor, and CI runs on
  hosts of either. The Steam Deck's Zen 2 cores are `EPYC-Rome`. The vendor is
  given too, because QEMU gives a KVM guest the host's vendor whatever the
  model. Without `cpu` the guest sees the host's CPU.
- `controllers` (optional): how many controllers are built into the machine.
  Every scenario that reaches the session waits for the compositor to report
  them. The Steam Deck's gamepad is not emulated: InputPlumber creates the
  controller from the other device its definition names, the keyboard.
- `touch_screen` (optional, default false): whether the built-in panel is a
  touch screen.
- `late_graphics` (optional, default false): whether the driver of the graphics
  card is one that the initrd lacks and that takes seconds to load, as those of
  NVIDIA's cards. The machine has QEMU's standard card, with one output, and a
  udev rule holds its driver back; the firmware's framebuffer is there first.
- `[dmi]` (optional): `sys_vendor`, `product_name`, `product_version`,
  `board_vendor` and `board_name`, exposed as SMBIOS system and baseboard
  information. DMI identifies the machine to userspace
  (`/sys/class/dmi/id`).
- `[[outputs]]`: one per screen, in guest connector order, with:
  - `connector` (required): the DRM connector the guest kernel creates for
    the screen, `Virtual-1` then `Virtual-2`;
  - `mode`: the physical mode, `"<W>x<H>"`;
  - `panel_orientation` (optional): `normal`, `upside_down`, `left_side_up`
    or `right_side_up`, as named by the kernel. In the VM, panel orientation
    reaches the kernel through `video=<connector>:panel_orientation=`
    because virtio-gpu has no panel quirks;
  - `built_in` (optional, default false): whether it is the machine's own
    panel, which the virtual connector does not tell. The VM marks it with the
    udev property `HEARTH_BUILT_IN`, as a real machine whose connector does not
    tell either would. Beside an external screen, the scenarios expect this
    panel to be off, as the shell leaves it for a display it has never seen.

`cargo test -p xtask` parses every twin, so a malformed file fails CI.
