# Test ROMs

Programs written for this repository and built from source by `cargo xtask`;
no ROM file is checked in.

- `hearth-test/`: a Game Boy Advance program for the game scenarios. A band at
  the top of the screen changes colour every frame, a row of squares lights up
  for held buttons, a square wave plays (an octave higher while A is held),
  and battery RAM holds the signature `HRTH`, then the boot count, the number
  of 60-frame periods played and the number of button presses, as
  little-endian 32-bit numbers.
  Build it with `cargo xtask test-rom`; it needs `arm-none-eabi-gcc`.
