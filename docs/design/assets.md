# Third-party assets

Hearth draws no art of its own. Every typeface, icon, avatar, button glyph and sound in the shell is an existing work published under a licence compatible with GPL-3.0-or-later, used unchanged but for its file format and for the pictures of player profiles, which are adapted as [below](#adding-an-asset), for the pictures of [themes](#themes), and for the drawings of controllers, which take the colours of the interface and leave out details too small to read. The shell draws only interface primitives: rectangles, rounded rectangles, rings and bars, coloured with the [design tokens](design-system.md#colour). Game art comes from the player's games, never from Hearth.

| Asset | Use | Version | Source | Licence |
|---|---|---|---|---|
| Manrope | Interface typeface, weight 500 of the variable font | 4.505, the Google Fonts build; a fontTools check of the file shows `pnum` and `tnum`, no alternate zero and no U+202F | [google/fonts, ofl/manrope](https://github.com/google/fonts/tree/main/ofl/manrope) | OFL-1.1 |
| Noto Sans, Noto Sans CJK, Noto Sans Arabic | Fallback for the scripts Manrope lacks, CJK and Arabic among them | As packaged by the image's distribution; Noto Sans CJK is not in the image yet | [notofonts](https://github.com/notofonts) | OFL-1.1 |
| Phosphor | Icons, fill style, bold for line glyphs ([Icons](design-system.md#icons)) | 2.1.1 (npm `@phosphor-icons/core`) | [phosphor-icons/core](https://github.com/phosphor-icons/core) | MIT |
| Pictures of player profiles | [Avatars](#avatars), seven collections | In the README of each | [Avatars](#avatars) | CC0-1.0, CC-BY-4.0, MIT and public domain, by collection |
| Pictures of the themes | What a player can have [behind Home](#themes), twelve pictures | In the README of the directory | [Themes](#themes) | CC-BY-SA-4.0, CC0-1.0 and public domain, by picture |
| Kenney Input Prompts | Controller button glyphs, in one colour: the filled buttons, the outline style of the others, the shoulder buttons with their letters | 1.5A | [kenney.nl/assets/input-prompts](https://kenney.nl/assets/input-prompts) | CC0-1.0 |
| 8th Gen Console Vector Gamepad Collection, by TheHoodieGuy02 | Drawings of the Xbox One, DualShock 4 and Joy-Con controllers on the [buttons of a game](content.md#buttons-of-a-game), without their background and the details too small to read there | `VectorGamepad.zip`, identified by its SHA-256 sum | [opengameart.org](https://opengameart.org/content/8th-gen-console-vector-gamepad-collection) | CC0-1.0 |
| Click & Chime, by Angelo Jabonite | Sounds of the start, of a launch and of the return from a game | 1.1.1, at commit `6d242f5`; WAV files converted to 48 kHz | [github.com/DAJabonite/click-and-chime-free](https://github.com/DAJabonite/click-and-chime-free) | CC0-1.0 |
| Material sound resources, by Google | The other interface sounds | The set has no version; Ogg Vorbis files decoded to WAV, from the copy in [materia-sound-theme](https://github.com/nana-4/materia-sound-theme) at commit `10d30e9` | [m2.material.io](https://m2.material.io/design/sound/sound-resources.html) | CC-BY-4.0, which asks to credit Google |

## Avatars

The pictures a player chooses from ([content.md](content.md#pictures)) are square JPEG files of 384 x 384 pixels, each made to fill the disc of an [Avatar](design-system.md#components). They come in seven collections, one per tab, in this order:

| Directory | Tab | Pictures | Work | Licence |
|---|---|---|---|---|
| `cubes` | Cubes | 40 | Models of [Cube Pets](https://kenney.nl/assets/cube-pets) 3.0 by Kenney, rendered | CC0-1.0 |
| `people` | People | 40 | Avatar styles [Jonna](https://www.dicebear.com/styles/jonna/) and Jonna Kids by DiceBear | CC0-1.0 |
| `cuddly` | Cuddly | 30 | Avatar styles [Bears](https://www.dicebear.com/styles/bears/), Cats and Dogs by DiceBear | CC0-1.0 |
| `birds-and-cats` | Birds and cats | 30 | [Cat Avatar Generator](https://framagit.org/Deevad/cat-avatar-generator) by David Revoy | CC-BY-4.0 |
| `round-animals` | Round animals | 30 | [Animal Pack Redux](https://kenney.nl/assets/animal-pack-redux) by Kenney | CC0-1.0 |
| `emoji` | Emoji | 28 | [Fluent Emoji](https://github.com/microsoft/fluentui-emoji) by Microsoft, 3D style | MIT |
| `prints` | Prints | 24 | Details of prints and drawings by Ohara Koson, from the Rijksmuseum | Public domain (CC-PDM-1.0) |

The README of each directory holds the exact sources, the credits and what was changed; every collection but Prints has a plain background behind the drawing. A profile stores `<directory>/<file name without .jpg>` (`cubes/fox`), unique across the collections. A picture that has shipped is never renamed or moved to another collection; one that a later version drops shows as an unknown one. The order in a tab is that of `crates/hearth-design/src/avatars.rs`. 384 pixels cover the largest disc of a 1080-line screen, `profileAvatar`; on a 2160-line one, a profile's page enlarges its picture.

## Themes

What a player can have behind Home ([content.md](content.md#themes)) is a picture of 16:9, 2560 pixels wide, or 2000 for the smallest original. Nine are wallpapers of KDE Plasma (CC-BY-SA-4.0), drawn to go behind an interface; two are photographs published by NASA and one is a print by Hokusai from the Metropolitan Museum of Art. The README of the directory names their authors, their sources and what was changed. Each was chosen for wide calm areas behind the row of the games, and none shows a game or its characters. A picture that has shipped is never renamed, as for the avatars; `crates/hearth-design/src/themes.rs` holds their order and the opacity of each ([ADR 0087](../adr/0087-a-theme-for-each-profile.md)).

## Where they live

Fonts are installed by the image and found through fontconfig; the shell names the family and never bundles a font file. The Noto fallbacks come from the distribution's packages; Manrope, which the distribution does not package, is in `image/typeface/`, from which the image and `CI` install it. Icons, avatars, themes, glyphs and sounds are vendored into the design crate under `crates/hearth-design/assets/<asset>/` (the avatars under `avatars/<collection>/`), which the shell, the recovery client ([ADR 0015](../adr/0015-text-is-a-client-surface.md)) and programs outside this repository ([ADR 0042](../adr/0042-a-shared-interface-library.md)) share, and the drawings of controllers, which the shell alone shows, under `crates/hearth-shell/assets/vector-gamepads/`; each directory holds the files Hearth uses, a README naming their source and version, and the upstream licence file, which the image installs under `/usr/share/licenses/`. Icons, glyphs, drawings and sounds are compiled into the programs; the pictures of the profiles, 7.8 MB, and those of the themes, 4 MB, are files that the image installs under `/usr/share/hearth/avatars/<collection>/` and `/usr/share/hearth/themes/`, and the shell reads one when it shows it. Only the files that one of these programs refers to are vendored: the icon names in [design-system.md](design-system.md#icons), the [avatars](#avatars) and [themes](#themes) above, the sound files in [design-system.md](design-system.md#sound) and the glyphs of the supported controller families.

## Licensing

Each vendored directory gets its own annotation in `REUSE.toml`, which overrides the repository-wide GPL-3.0-or-later default for those paths, with the upstream copyright line and SPDX identifier, and `LICENSES/`, which holds `MIT.txt` and `CC0-1.0.txt`, `CC-BY-4.0.txt` for the pictures by David Revoy and the sounds by Google, `CC-PDM-1.0.txt` for the prints and the pictures of NASA, and `CC-BY-SA-4.0.txt` for the wallpapers of KDE, gains `OFL-1.1.txt` (the boot scene and the failure screens render the wordmark in Manrope). Settings > System > About > Open source licences lists every asset above with its licence text, read from the files the image installs. CC-BY-4.0 asks for more than the text of the licence: the entry of Birds and cats names David Revoy, links to the source and to the licence and says that the drawings were changed, as the README of the directory does; that of the Material sound resources credits Google and links to both. CC-BY-SA-4.0 asks for the same, and that the changed pictures keep that licence, which they do; it does not reach the programs that show them.

## Adding an asset

An asset is added only when the interface needs it and an existing free work provides it. The pull request names the asset, its version, its source and its licence in the table above. A drawing, sound or typeface made for Hearth is not accepted, and neither is a copy of an existing one modified in anything but its file format, but for a picture of a profile, which may be cropped, scaled, rendered from the author's model, assembled from the author's own parts or set on a plain background, as its licence allows, and for a picture of a theme, which may be cropped, scaled and converted: when no existing work fits, the design changes instead.
