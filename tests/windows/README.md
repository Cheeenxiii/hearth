# Windows test game

A Windows program written for this repository, built by
`cargo xtask test-windows-game` with `x86_64-w64-mingw32-gcc`. The same command
makes its installer from `game.wxs`, with the `wixl` of msitools: an MSI package
that puts the program and a file in a folder of its own, and a shortcut in the
Start menu.

`patch.wxs` makes a patch, which adds a file to the folder of the game.

`asking.wxs` makes a second installer, which installs the same program under another
name, but only for someone who answers: it opens the window of `question.c`, which
wants a word typed, then a click on a button at the right of its middle, even when
the installation is silent.

It draws a white picture with Direct3D 11, through shaders of its own, and plays
until it is stopped. Without a Vulkan driver, it ends at once. The `games` and
`windows-game` scenarios read what it writes, as a game writes its saves:

- `picture`, beside the program: one more byte each time it starts, once its
  first picture has been drawn;
- `loopback`, in `%APPDATA%\Hearth Test`, once it has received its own message
  through the local address;
- `played`, there too: one more byte every 100 ms;
- `presses`, there too: one more byte each time a button of the first
  controller goes down, as XInput reports it.

It plays a tone of 440 Hz as long as it runs, for the harness to hear.

Named `crash.exe`, it fails with an access violation once its first picture has
been drawn.
