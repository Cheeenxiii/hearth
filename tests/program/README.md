# Native test game

A program for Linux written for this repository, with its recipe. `cargo xtask
test-program` builds it, and writes in `out/program/drive` the USB drive that
installs it: the recipe file, the archive that the recipe downloads, and
`original.dat`, the file that the recipe asks the player for.

The preparation copies that file into the home directory; the game ends at once
without it. It then shows a white window and plays until it is stopped. The
`native-game` scenario reads what it writes, as a game writes its saves:

- `picture`, beside the program: one more byte each time it starts, once its
  first picture is with the compositor;
- `played`, in the home directory: one more byte every 100 ms;
- `presses`, there too: one more byte each time a button of the first
  controller goes down, as `/dev/input` reports it;
- `typed`, there too: what is typed into its window, which is one text field,
  with Enter as a new line.

It plays a tone of 440 Hz as long as it runs, for the harness to hear. It ends
if PipeWire shows it anything but the outputs and what a stream needs, lets it
change them, or lets it be an output itself. It also ends if its network does not lead
to the server of the harness and the resolver, or leads to a loopback address of the console.

Of the image, it uses only what [recipes can count on](../../protocols/recipe-offers.txt).
