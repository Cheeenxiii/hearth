# 0021: Game visuals: the package's cover, then an image beside the game, then a plain tile

Status: accepted (2026-12-21), amended (2026-12-22, 2026-12-23: a plain tile in place of one coloured from the game id, and 2026-12-24: covers without the band of their console)

## Context
A game shows its cover in the library, on home and in game options ([experience.md](../design/experience.md#home), [content.md](../design/content.md#game-options)). The owner of the project asked for covers during the import too, in its Choose step, before anything is copied ([content.md](../design/content.md#import)). Hearth ships no art ([assets.md](../design/assets.md)), so every cover comes from the player. [ADR 0018](0018-game-library.md) made `.hearth` packages the only way to bring one, which leaves most games, raw files and ZIP archives that players already own, without a cover unless the player builds a package on a computer.

Players who keep covers keep them beside their games: frontends on other systems read an image of the game's name from a folder, and collections of zipped games often ship an image of the archive's name next to it. The earlier Hearth prototype read package art, with fixed limits (PNG, JPEG or WebP, at most 8 MiB, no side over 4096 px, no animation), and let package art win over any other source so that a stale image could not hide the package's. Those limits fit a cover decoded on a handheld; WebP is dropped below for the reason given.

[ADR 0020](0020-offline-first-and-player-engines.md) keeps the console fully usable offline and welcomes online features as a bonus.

## Decision
- **Sources, in order.** A game's cover is the first of:
  1. the cover its `.hearth` package names ([ADR 0018](0018-game-library.md#decision));
  2. an image beside the game file with the same name, case ignored: `Zelda (USA).png` or `.jpg` next to `Zelda (USA).sfc` in a folder of the drive, or next to the game's entry in a folder of its ZIP archive. An image named like an archive or a package is the cover of the game it holds, if it holds exactly one: `Ecco.zip` and `Ecco.jpg`. When several images share the name, a PNG wins over a JPEG, then the name that sorts first, so the choice never depends on the order in which the drive lists its folder; the choice is by name, and an image chosen that fails its checks leaves the game without a cover;
  3. the icon a game embeds, for the systems whose files carry one (the DS banner, the 3DS SMDH), read when those systems arrive in M4;
  4. otherwise the plain tile ([GameTile](../design/design-system.md#components)), drawn from interface primitives.
- **Checks.** A cover is a PNG or JPEG image of at most 8 MiB, with no side of zero or over 4096 px, and not animated (an APNG `acTL` chunk is refused); a JPEG must be 8-bit, baseline, extended or progressive, Huffman-coded (`SOF0` to `SOF2`), which common decoders all read. The library reads only the headers to check this; the shell decodes, and shows the plain tile for a cover it cannot decode. The library decodes the covers of some systems at import ([amended](#amended-2026-12-24)). The scan checks only the size a package declares for its cover, so a package whose cover fails its checks is listed, shows its plain tile in the Choose step, and fails at import as "Damaged file". These checks are stricter than the signature check of [ADR 0018](0018-game-library.md#decision): a format 1 package whose cover is animated, larger than 4096 px, or a JPEG that is not 8-bit and Huffman-coded, accepted before, is now refused. No package has been published yet, so the format number stays 1. An image beside a game that fails is ignored and the game imports without it: the player did not ask for a cover by packing one, so a bad image must not cost them the game.
- **Shape.** The cover is stored as given, `cover.png` or `cover.jpg` in the game's directory, whatever its aspect ratio. The shell never stretches it: a square tile is filled by cropping, and pages that show art in its own aspect ratio ([game details](../design/content.md#game-details)) show it whole, or without its band ([amended](#amended-2026-12-24)).
- **Before the copy.** The scan records where each candidate's cover is, without reading it. `Candidate::read_cover` reads and checks it from the drive when the shell shows the row, off the UI thread; the copy reads it again and installs it with the game.
- **Online covers later.** Under [ADR 0020](0020-offline-first-and-player-engines.md), an online source such as libretro-thumbnails may fill the gap after the console gains a network stack: fetched only when the player has set up a network, never on the scan, import or launch path, stored like a player's image, and never required. It needs its own record, with a review of the source's terms, before it is built.

## Alternatives rejected
- **Packages as the only source of covers** ([ADR 0018](0018-game-library.md#alternatives-rejected)): reversed here. Its objections were the missing integrity check, a naming rule to explain, and a second way to do what packages do. The header checks above replace the integrity check, the rule is one sentence of the import help, and the second way is how players already keep covers.
- **WebP**: not read by every image decoder the shell could use, and players' covers are PNG or JPEG.
- **Resizing at import**: work the shell's decoder does when it shows the cover; the size and side limits already bound the decode.
- **Scanning a covers folder (`covers/<name>.png`, `Named_Boxarts/`)**: several conventions to support and to explain for little gain over "next to the game".
- **A generated placeholder image**: it would be art made by Hearth; the plain tile is an interface primitive.

## Consequences
- Raw files and ZIP archives get covers without a package.
- Each row of the Choose step starts with the game's cover (`rowArt`, cropped square), or its plain tile; the import help says to put a PNG or JPEG image with the same name next to a game ([content.md](../design/content.md#import)).
- The scan lists each folder before examining its files, keeping in memory the names of that folder's games, archives and images only. Images are not opened or measured until a cover is read.
- Covers can be shown in the Choose step. Reading one is a drive read per visible row; for a game inside an archive it also opens the archive, which reads its central directory again (at most 16 MiB, [ADR 0018](0018-game-library.md#decision)).
- An image that fails the checks shows nowhere, without a message: the game shows its plain tile.

## What would change it
A licence-compatible source of box art keyed by hash; an online cover source (its own record, under [ADR 0020](0020-offline-first-and-player-engines.md)); a system whose game files carry an icon (M4); a decoder in the shell that reads WebP everywhere Hearth runs.

## Amended (2026-12-22)
The size and side limits do not bound the decode of a JPEG: each scan costs the decoder a pass over the whole image and can take a few bytes, so 8 MiB can hold minutes of work. A JPEG with more than 100 start-of-scan markers is therefore refused like any cover that fails its checks; encoders write about ten scans. The markers are counted over the whole file, whatever their place, so that no decoder can find more scans than the check did.

## Amended (2026-12-24)
The covers players own are mostly fronts of boxes, and those of consoles print the console's name in a band along one side. Nothing else on Home says what a game ran on, and a player must be able to forget it. A cover therefore shows without that band.

- **What shows, in order.** The player's image as it is, when it has no band; the front of a box without its band, and in a square tile the top of what is left, where most boxes have their title; the whole image, when a band is not recognised with certainty; the plain tile, without an image. The shape of an image decides nothing: the boxes of Game Boy games are square too.
- **The file is never changed.** The library stores the player's image as before, and beside it, in the table `cover_trims`, what each side leaves out, in thousandths of its size. No row means the whole image, so undoing a trim is deleting its row. A version rolled back to ignores the table and shows the whole cover. It may also import the game again with another cover and leave the row behind, so a row holds the date its game was added, which every import writes, and counts only while the two agree.
- **When.** At import, once the image is copied; for the Choose step, when a row reads its cover; and when a lost row is written again for a game the catalog knows. Showing a cover later costs nothing more.
- **A band is described by measurements alone.** `hearth-library` holds no picture, average or other data derived from the front of a box: such a reference would be made from art without a licence, for a gain the figures below do not ask for. A design is the shape of its box, the colour of its paper and of its letters, and the places of both. The image is reduced to 200 by 200 cells, and must hold plain paper on both sides of the letters (75 % of each margin), and letters in each sixth of their length; a scan may be off by three cells. An image that misses one of these shows whole: a name left on a cover costs less than art cut from one. The cut is where the paper ends near the place the design gives, and at that place when the art is as pale as the paper.
- **Systems.** Game Boy, Game Boy Color, Game Boy Advance, and the Mega Drive boxes with a band along their side. Its other boxes carry the name in an arch or in a corner, which no straight cut removes, and those of the NES and the Super Nintendo have no such band, or lose their title in a square: they show whole. The designs of the PlayStation, the DS, the 3DS and the PSP come with M6. The tool of M13 will let the player move or undo a trim before the game reaches the console.
- **Decoding in the library.** The library reads pixels from now on, with `png` and `zune-jpeg`, the second without its vector instructions so that neither has unsafe code, within the limits of size, side and scans above. An image they cannot decode shows whole, and stays the shell's to judge.

Measured on fronts of boxes of the best-known games, read for the measurement and kept nowhere in this repository:

| Boxes | Trimmed |
| --- | --- |
| Game Boy, Europe and North America | 158 of 174 |
| Game Boy Color, Europe and North America | 164 of 169 |
| Game Boy Advance, Europe and North America | 172 of 175 |
| Game Boy, Color and Advance, Japan, most without a band | 39 of 117 |
| Mega Drive and Genesis, about half without a band along the side | 76 of 204 |
| 1,988 crops of box art without a band, each in 3 shapes of box and against the designs of 3 consoles | 11 of 17,892 |

The designs were measured on some of the same boxes, so other games may do a little worse. What is not trimmed shows whole.

Alternatives rejected: comparing with a stored picture of each band, for the reason above; cutting a fixed width by the console alone, which cuts the art of every image that has no band; writing the trimmed image in place of the player's, which cannot be undone; trimming in the shell when it shows a cover, which decodes every cover again at each start.

Games imported before this amendment keep their whole cover until they are removed and imported again: no image of the system has been published, so there is no library to bring up to date.
