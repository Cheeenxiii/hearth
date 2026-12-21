# Third-party assets

Hearth draws no art of its own. Every typeface, icon, button glyph and sound in the shell is an existing work published under a licence compatible with GPL-3.0-or-later, used unchanged. The shell draws only interface primitives: rectangles, rounded rectangles, rings and bars, coloured with the [design tokens](design-system.md#colour). Game art comes from the player's games, never from Hearth.

| Asset | Use | Version | Source | Licence |
|---|---|---|---|---|
| Atkinson Hyperlegible Next | Interface typeface, weights 400 and 700 | Upstream commit `7925f50` of 2025-02-21, the static TTF files, installed by the image build (the mockups use the Google Fonts build of 2025-09-05); a fontTools check of the Google Fonts files shows `pnum` and `tnum` and no `zero`, `ss01` or other alternate zero | [googlefonts/atkinson-hyperlegible-next](https://github.com/googlefonts/atkinson-hyperlegible-next) | OFL-1.1 |
| Noto Sans, Noto Sans CJK, Noto Sans Arabic | Fallback for Greek, Cyrillic, CJK and Arabic text | As packaged by the image's distribution; Noto Sans CJK is not in the image yet | [notofonts](https://github.com/notofonts) | OFL-1.1 |
| Material Symbols Rounded | Icons, weight 400, unfilled | 0.51.0 (npm `@material-symbols/svg-400`) | [google/material-design-icons](https://github.com/google/material-design-icons) | Apache-2.0 |
| Kenney Input Prompts | Controller button glyphs | 1.5 | [kenney.nl/assets/input-prompts](https://www.kenney.nl/assets/input-prompts) | CC0-1.0 |
| Kenney Interface Sounds | Interface sounds | 1.0 (WAV files from the 1.0.0 release of [Calinou/kenney-interface-sounds](https://github.com/Calinou/kenney-interface-sounds)) | [kenney.nl/assets/interface-sounds](https://kenney.nl/assets/interface-sounds) | CC0-1.0 |

## Where they live

Fonts are installed by the image and found through fontconfig; the shell names the family and never bundles a font file. The Noto fallbacks come from the distribution's packages; Atkinson Hyperlegible Next is fetched by the image build from its upstream repository at a pinned commit and checked against SHA-256 sums. Icons, glyphs and sounds are vendored into the design crate under `crates/hearth-design/assets/<asset>/`, which the shell and the recovery client share ([ADR 0015](../adr/0015-text-is-a-client-surface.md)), each directory holding the files Hearth uses and a README naming their source and version; the licence texts are in `LICENSES/`. Only the files the shell refers to are vendored: the icon names in [design-system.md](design-system.md#icons), the sound files in [design-system.md](design-system.md#sound) and the glyphs of the supported controller families.

## Licensing

Each vendored directory gets its own annotation in `REUSE.toml`, which overrides the repository-wide GPL-3.0-or-later default for those paths, with the upstream copyright line and SPDX identifier, and `LICENSES/` gains `Apache-2.0.txt`, `CC0-1.0.txt` and `OFL-1.1.txt` (the boot scene and the failure screens render the wordmark in Atkinson Hyperlegible Next). Settings > System > About > Open source licences lists every asset above with its licence text, read from the files the image installs.

## Adding an asset

An asset is added only when the interface needs it and an existing free work provides it. The pull request names the asset, its version, its source and its licence in the table above. A drawing, sound or typeface made for Hearth is not accepted, and neither is a modified copy of an existing one: when no existing work fits, the design changes instead.
