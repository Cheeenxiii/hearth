# Hardware twins

A twin describes everything the guest software sees of one machine: its
identity (DMI) and its screens. Game controllers will be added later as USB gadgets
on the guest's dummy host controller, replaying recordings. Twins are test data, not product code: `cargo xtask vm --twin <name>`
boots the image in QEMU as that machine.

Each `<name>.toml` file holds:

- `description`: the machine, in plain words.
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
    tell either would.

`cargo test -p xtask` parses every twin, so a malformed file fails CI.
