# 0021: Game visuals: the package's cover, then an image beside the game, then a plain tile

Status: accepted (2026-12-21), amended (2026-12-22, 2026-12-23: a plain tile in place of one coloured from the game id, and 2026-12-25: covers shown whole)

## Context
A game shows its cover in the library, on home and on the page of the game ([experience.md](../design/experience.md#home), [content.md](../design/content.md#game-page)). The owner of the project asked for covers during the import too, in its Choose step, before anything is copied ([content.md](../design/content.md#import)). Hearth ships no art ([assets.md](../design/assets.md)), so every cover comes from the player. [ADR 0018](0018-game-library.md) made `.hearth` packages the only way to bring one, which leaves most games, raw files and ZIP archives that players already own, without a cover unless the player builds a package on a computer.

Players who keep covers keep them beside their games: frontends on other systems read an image of the game's name from a folder, and collections of zipped games often ship an image of the archive's name next to it. The earlier Hearth prototype read package art, with fixed limits (PNG, JPEG or WebP, at most 8 MiB, no side over 4096 px, no animation), and let package art win over any other source so that a stale image could not hide the package's. Those limits fit a cover decoded on a handheld; WebP is dropped below for the reason given.

[ADR 0020](0020-offline-first-and-player-engines.md) keeps the console fully usable offline and welcomes online features as a bonus.

## Decision
- **Sources, in order.** A game's cover is the first of:
  1. the cover its `.hearth` package names ([ADR 0018](0018-game-library.md#decision));
  2. an image beside the game file with the same name, case ignored: `Zelda (USA).png` or `.jpg` next to `Zelda (USA).sfc` in a folder of the drive, or next to the game's entry in a folder of its ZIP archive. An image named like an archive or a package is the cover of the game it holds, if it holds exactly one: `Ecco.zip` and `Ecco.jpg`. When several images share the name, a PNG wins over a JPEG, then the name that sorts first, so the choice never depends on the order in which the drive lists its folder; the choice is by name, and an image chosen that fails its checks leaves the game without a cover;
  3. the icon a game embeds, for the systems whose files carry one (the DS banner, the 3DS SMDH), read when those systems arrive;
  4. otherwise the plain tile ([GameTile](../design/design-system.md#components)), drawn from interface primitives.
- **Checks.** A cover is a PNG or JPEG image of at most 8 MiB, with no side of zero or over 4096 px, and not animated (an APNG `acTL` chunk is refused); a JPEG must be 8-bit, baseline, extended or progressive, Huffman-coded (`SOF0` to `SOF2`), which common decoders all read. The library reads only the headers to check this; the shell decodes, and shows the plain tile for a cover it cannot decode. The scan checks only the size a package declares for its cover, so a package whose cover fails its checks is listed, shows its plain tile in the Choose step, and fails at import as "Damaged file". These checks are stricter than the signature check of [ADR 0018](0018-game-library.md#decision): a format 1 package whose cover is animated, larger than 4096 px, or a JPEG that is not 8-bit and Huffman-coded, accepted before, is now refused. No package has been published yet, so the format number stays 1. An image beside a game that fails is ignored and the game imports without it: the player did not ask for a cover by packing one, so a bad image must not cost them the game.
- **Shape.** The cover is stored as given, `cover.png` or `cover.jpg` in the game's directory, whatever its aspect ratio. The shell never stretches it. A square tile shows it whole on a blurred ground of its own colours, on the page of the game too ([2026-12-25](#amended-2026-12-25)).
- **Before the copy.** The scan records where each candidate's cover is, without reading it. `Candidate::read_cover` reads and checks it from the drive when the shell shows the row, off the UI thread; the copy reads it again and installs it with the game.
- **Online covers later.** Under [ADR 0020](0020-offline-first-and-player-engines.md), an online source such as libretro-thumbnails may fill the gap after the console gains a network stack: fetched only when the player has set up a network, never on the scan, import or launch path, stored like a player's image, and never required. It needs its own record, with a review of the source's terms, before it is built.

## Alternatives rejected
- **Packages as the only source of covers** ([ADR 0018](0018-game-library.md#alternatives-rejected)): reversed here. Its objections were the missing integrity check, a naming rule to explain, and a second way to do what packages do. The header checks above replace the integrity check, the rule is one sentence of the import help, and the second way is how players already keep covers.
- **WebP**: not read by every image decoder the shell could use, and players' covers are PNG or JPEG.
- **Decoding and resizing at import**: an image decoder in the library for work the shell's decoder does when it shows the cover; the size and side limits already bound the decode.
- **Scanning a covers folder (`covers/<name>.png`, `Named_Boxarts/`)**: several conventions to support and to explain for little gain over "next to the game".
- **A generated placeholder image**: it would be art made by Hearth; the plain tile is an interface primitive.

## Consequences
- Raw files and ZIP archives get covers without a package.
- Each row of the Choose step starts with the game's cover (`rowArt`), or its plain tile; the import help says to put a PNG or JPEG image with the same name next to a game ([content.md](../design/content.md#import)).
- The scan lists each folder before examining its files, keeping in memory the names of that folder's games, archives and images only. Images are not opened or measured until a cover is read.
- Covers can be shown in the Choose step. Reading one is a drive read per visible row; for a game inside an archive it also opens the archive, which reads its central directory again (at most 16 MiB, [ADR 0018](0018-game-library.md#decision)).
- An image that fails the checks shows nowhere, without a message: the game shows its plain tile.

## What would change it
A licence-compatible source of box art keyed by hash; an online cover source (its own record, under [ADR 0020](0020-offline-first-and-player-engines.md)); a system whose game files carry an icon; a decoder in the shell that reads WebP everywhere Hearth runs.

## Amended (2026-12-22)
The size and side limits do not bound the decode of a JPEG: each scan costs the decoder a pass over the whole image and can take a few bytes, so 8 MiB can hold minutes of work. A JPEG with more than 100 start-of-scan markers is therefore refused like any cover that fails its checks; encoders write about ten scans. The markers are counted over the whole file, whatever their place, so that no decoder can find more scans than the check did.

## Amended (2026-12-25)
A tile used to be filled by cropping, which cut the title of a wide or a tall box. The owner of the project chose among real captures: the cover is now whole in its square, on a ground made from its own colours ([GameTile](../design/design-system.md#components)). Rejected: tiles in the shape of each cover, which break the row and the grid.

A cover is shown with everything on it: Hearth never trims the band or the logo that a box carries, neither on a player's cover nor on one it would fetch later.

The ground is the texture of the cover drawn on a few pixels and enlarged, so it costs neither a second reading of the file nor an effect at each frame.
