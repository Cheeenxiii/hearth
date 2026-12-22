# Third-party assets

Hearth draws no art of its own. Every typeface, icon, button glyph and sound in the shell is an existing work published under a licence compatible with GPL-3.0-or-later, used unchanged but for its file format. The shell draws only interface primitives: rectangles, rounded rectangles, rings and bars, coloured with the [design tokens](design-system.md#colour). Game art comes from the player's games, never from Hearth.

| Asset | Use | Version | Source | Licence |
|---|---|---|---|---|
| Manrope | Interface typeface, weight 500 of the variable font | 4.505, the Google Fonts build; a fontTools check of the file shows `pnum` and `tnum`, no alternate zero and no U+202F | [google/fonts, ofl/manrope](https://github.com/google/fonts/tree/main/ofl/manrope) | OFL-1.1 |
| Noto Sans, Noto Sans CJK, Noto Sans Arabic | Fallback for the scripts Manrope lacks, CJK and Arabic among them | As packaged by the image's distribution; Noto Sans CJK is not in the image yet | [notofonts](https://github.com/notofonts) | OFL-1.1 |
| Phosphor | Icons, fill style, bold for line glyphs ([Icons](design-system.md#icons)) | 2.1.1 (npm `@phosphor-icons/core`) | [phosphor-icons/core](https://github.com/phosphor-icons/core) | MIT |
| Kenney Input Prompts | Controller button glyphs, in one colour: the filled buttons, the outline style of the others | 1.5A | [kenney.nl/assets/input-prompts](https://kenney.nl/assets/input-prompts) | CC0-1.0 |
| Material sound resources, by Google | Interface sounds | The set has no version; Ogg Vorbis files decoded to WAV, from the copy in [materia-sound-theme](https://github.com/nana-4/materia-sound-theme) at commit `10d30e9` | [m2.material.io](https://m2.material.io/design/sound/sound-resources.html) | CC-BY-4.0, which asks to credit Google |

## Where they live

Fonts are installed by the image and found through fontconfig; the shell names the family and never bundles a font file. The Noto fallbacks come from the distribution's packages; Manrope, which the distribution does not package, is fetched by the image build from its source at a pinned commit and checked against a SHA-256 sum. Icons, glyphs and sounds are vendored into the design crate under `crates/hearth-design/assets/<asset>/`, which the shell and the recovery client share ([ADR 0015](../adr/0015-text-is-a-client-surface.md)), each directory holding the files Hearth uses, a README naming their source and version, and the upstream licence file, which the image installs under `/usr/share/licenses/`. Only the files the shell refers to are vendored: the icon names in [design-system.md](design-system.md#icons), the sound files in [design-system.md](design-system.md#sound) and the glyphs of the supported controller families.

## Licensing

Each vendored directory gets its own annotation in `REUSE.toml`, which overrides the repository-wide GPL-3.0-or-later default for those paths, with the upstream copyright line and SPDX identifier, and `LICENSES/`, which already holds `MIT.txt`, `CC0-1.0.txt` and `CC-BY-4.0.txt`, gains `OFL-1.1.txt` (the boot scene and the failure screens render the wordmark in Manrope). Settings > System > About > Open source licences lists every asset above with its licence text, read from the files the image installs.

## Adding an asset

An asset is added only when the interface needs it and an existing free work provides it. The pull request names the asset, its version, its source and its licence in the table above. A drawing, sound or typeface made for Hearth is not accepted, and neither is a copy of an existing one modified in anything but its file format: when no existing work fits, the design changes instead.
