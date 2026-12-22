# Third-party assets

Hearth draws no art of its own. Every typeface, icon, button glyph and sound in the shell is an existing work published under a licence compatible with GPL-3.0-or-later, used unchanged but for its colours, which are the interface's; of a drawing of a controller, details too small to read are left out. The shell draws only interface primitives: rectangles, rounded rectangles, rings and bars, coloured with the [design tokens](design-system.md#colour). Game art comes from the player's games, never from Hearth.

| Asset | Use | Version | Source | Licence |
|---|---|---|---|---|
| Manrope | Interface typeface, weight 500 of the variable font | 4.505, the Google Fonts build; a fontTools check of the file shows `pnum` and `tnum`, no alternate zero and no U+202F | [google/fonts, ofl/manrope](https://github.com/google/fonts/tree/main/ofl/manrope) | OFL-1.1 |
| Noto Sans, Noto Sans CJK, Noto Sans Arabic | Fallback for the scripts Manrope lacks, CJK and Arabic among them | As packaged by the image's distribution; Noto Sans CJK is not in the image yet | [notofonts](https://github.com/notofonts) | OFL-1.1 |
| Phosphor | Icons, fill style, bold for line glyphs ([Icons](design-system.md#icons)) | 2.1.1 (npm `@phosphor-icons/core`) | [phosphor-icons/core](https://github.com/phosphor-icons/core) | MIT |
| Kenney Input Prompts | Controller button glyphs, in one colour: the filled buttons, the outline style of the others | 1.5A | [kenney.nl/assets/input-prompts](https://kenney.nl/assets/input-prompts) | CC0-1.0 |
| 8th Gen Console Vector Gamepad Collection, by TheHoodieGuy02 | Drawings of the Xbox One, DualShock 4 and Joy-Con controllers on the [buttons of a game](content.md#buttons-of-a-game), without their background and the details too small to read there | `VectorGamepad.zip`, identified by its SHA-256 sum | [opengameart.org](https://opengameart.org/content/8th-gen-console-vector-gamepad-collection) | CC0-1.0 |
| Kenney Interface Sounds | Interface sounds | 1.0 (WAV files from the 1.0.0 release of [Calinou/kenney-interface-sounds](https://github.com/Calinou/kenney-interface-sounds)) | [kenney.nl/assets/interface-sounds](https://kenney.nl/assets/interface-sounds) | CC0-1.0 |

## Where they live

Fonts are installed by the image and found through fontconfig; the shell names the family and never bundles a font file. The Noto fallbacks come from the distribution's packages; Manrope, which the distribution does not package, is fetched by the image build from its source at a pinned commit and checked against a SHA-256 sum. Icons, glyphs and sounds are vendored into the design crate under `crates/hearth-design/assets/<asset>/`, which the shell and the recovery client share ([ADR 0015](../adr/0015-text-is-a-client-surface.md)), and the drawings of controllers, which the shell alone shows, under `crates/hearth-shell/assets/vector-gamepads/`; each directory holds the files Hearth uses, a README naming their source and version, and the upstream licence file, which the image installs under `/usr/share/licenses/`. Only the files the shell refers to are vendored: the icon names in [design-system.md](design-system.md#icons), the sound files in [design-system.md](design-system.md#sound) and the glyphs of the supported controller families.

## Licensing

Each vendored directory gets its own annotation in `REUSE.toml`, which overrides the repository-wide GPL-3.0-or-later default for those paths, with the upstream copyright line and SPDX identifier, and `LICENSES/`, which already holds `MIT.txt` and `CC0-1.0.txt`, gains `OFL-1.1.txt` (the boot scene and the failure screens render the wordmark in Manrope). Settings > System > About > Open source licences lists every asset above with its licence text, read from the files the image installs.

## Adding an asset

An asset is added only when the interface needs it and an existing free work provides it. The pull request names the asset, its version, its source and its licence in the table above. A drawing, sound or typeface made for Hearth is not accepted, and neither is a modified copy of an existing one: when no existing work fits, the design changes instead.
