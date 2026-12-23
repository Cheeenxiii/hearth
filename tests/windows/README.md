# Windows test game

A Windows program written for this repository, built by
`cargo xtask test-windows-game` with `x86_64-w64-mingw32-gcc`.

It opens a window and plays until it is stopped. The `games` and
`windows-game` scenarios read what it writes, as a game writes its saves:

- `picture`, beside the program, once its window has been drawn;
- `loopback`, in `%APPDATA%\Hearth Test`, once it has received its own message
  through the local address;
- `played`, there too: one more byte every 100 ms.

Named `crash.exe`, it fails with an access violation once its window has been
drawn.
