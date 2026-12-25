# First try on an Anbernic handheld with an H700

How to try Hearth on one of these consoles from a card, without opening it, and what to report. **Nobody has done it yet**: what this page says of the console itself is read in sources and unverified, and a dark screen is a likely result. It is a useful one too, with the report that the card then holds.

Nothing is installed. The system runs from the card, keeps its state in memory, and never writes to another card or to the memory of the console ([ADR 0061](adr/0061-a-drive-that-tests-a-machine.md), [ADR 0069](adr/0069-a-family-with-a-kernel-of-its-own.md)). **To go back, take the card out** and put back the one that was there.

You need a card of 16 GB or more, which will be erased, and a computer with Linux to prepare it.

## 1. Prepare the card

Find the console here. Some were made with two panels, and nothing outside tells which: start with the first name.

| Console | Name | If the screen stays dark |
|---|---|---|
| RG28XX | `rg28xx` | |
| RG34XX | `rg34xx` | |
| RG34XX SP | `rg34xx-sp` | `rg34xx-sp-v2` |
| RG35XX 2024 | `rg35xx-2024` | `rg35xx-2024-rev6` |
| RG35XX Plus | `rg35xx-plus` | `rg35xx-plus-rev6` |
| RG35XX H | `rg35xx-h` | `rg35xx-h-rev6` |
| RG35XX SP | `rg35xx-sp` | `rg35xx-sp-v2` |
| RG35XX Pro | `rg35xx-pro` | |
| RG40XX H | `rg40xx-h` | `rg40xx-h-v2` |
| RG40XX V | `rg40xx-v` | `rg40xx-v-v2` |
| RG CubeXX | `rgcubexx` | |
| RG SP | `rg-sp` | |

The image comes from a successful run of the workflow [`image-arm64`](https://github.com/hearth-console/hearth/actions/workflows/image-arm64.yml), which keeps it for seven days. With [GitHub's command line](https://cli.github.com/), Rust, mtools, dosfstools, fdisk and zstd installed, in this repository:

```sh
gh run download <number of the run> --name family-h700 --dir out
zstd -d out/hearth-h700.raw.zst
cargo xtask card h700 rg35xx-h --self-test --image out/hearth-h700.raw
```

This makes `out/card/hearth-self-test-rg35xx-h.raw`. Write it to the card with a program such as [balenaEtcher](https://etcher.balena.io/), which works on any computer.

## 2. Start

1. Turn the console off, and take out its cards.
2. Put the new card in the slot of the system, the one marked TF1 or INT if there are two.
3. Charge the console or plug it in, then turn it on.

| Stage | What should be seen |
|---|---|
| The console reads the card | Its green light |
| The boot loader | A dark screen, for some seconds: it has no picture |
| Linux | Lines of text |
| Hearth | The first screen, which the buttons of the console move through |

Wait three minutes before deciding that a stage is not coming.

If Hearth appears, everything is done with the console's own buttons. Try the directions, the sticks, each button, the volume, the sound with and without headphones, the brightness, Wi-Fi, a USB controller, and a game. Then hold the power button for three seconds and choose **Power off**.

## 3. If it stops

- **Text that no longer moves**: photograph the last lines.
- **A dark screen**: wait the three minutes, then hold the power button until the green light goes out.

Then put the card in a computer. It shows a drive named `HEARTH`, with one folder for each start that got far enough:

| Green light | Folder in `HEARTH` | What it means | What to do |
|---|---|---|---|
| Yes | Yes | The system runs, and only the screen is wrong | Try the second name of the table, if there is one, and send the folder |
| Yes | No | It stopped before the card could be written | Try the second name too, and photograph any text |
| No | No | The console did not start from the card | Try the other slot, write the card again, or try another card |

Each name needs the card to be made and written again, which erases the folders: copy them to the computer first.

## 4. What to report

Open an [issue](https://github.com/hearth-console/hearth/issues) with:

- the console, and any version written on its box or its back;
- the name used for the card, and the number of the run;
- the last stage that was seen, the green light, and a photograph if there was text;
- what worked and what did not, if Hearth appeared;
- the folder from `HEARTH`, once read: it holds identifiers of the console and of what was connected to it, such as hardware addresses.

The result goes in the [hardware log](hardware-log.md).
