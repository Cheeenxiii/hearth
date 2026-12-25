# 0087: A theme for each profile: a picture behind Home

Status: accepted (2026-12-25). Amends [0029](0029-player-profiles.md), under which no setting depends on the profile.

## Context

Hearth has one look: a graphite interface on a flat background, so that the only colour comes from the games. The milestone "Themes" lets each player make Home their own, without touching the layout, the navigation or the colours of the interface, and without the art of a game behind Home. Hearth makes no art, so a theme can only show existing works under a free licence.

The Switch has two themes, white and black ([Nintendo Support](https://www.nintendo.com/au/support/articles/how-to-change-the-theme/)). The PS5 has none, and its Welcome hub, one page of its home, takes a picture that the player chooses ([PlayStation Support](https://www.playstation.com/en-us/support/account/welcome-hub/)).

Text over a picture is hard to read when the picture is bright or busy there, and the text of Home is at every edge of the screen.

## Decision

- **A theme is a picture behind Home's recent view, or none.** It changes nothing else: neither a colour of the interface, nor an icon, nor a sound. The first one, Graphite, is the flat background of before, and that of every profile whose player chose nothing.
- **Every other screen stays flat**: the library, Settings, the page of a game, dialogs, quick access and the companion screen. They hold dense text in three greys, and lists that fade into the background at their edges.
- **It belongs to the profile.** Changing profile changes what is behind Home with the games and the avatar. It is chosen in Settings > Display, whose first row, "Theme", opens the list, with a small Home over the focused one at its side. It is the only setting that follows the profile: the others adapt the console to its screen, its room and its controllers, and not to a taste.
- **The library stores it by name**, in a table `themes` of `library.sqlite` (`profile`, `theme`), an addition that an earlier version ignores. A profile without a row, or with a name this version does not know, has the first theme. A theme that has shipped is never renamed. Removing a profile deletes its row; the row that an earlier version leaves there is read by nothing, since the id of a profile is never used again.
- **Each picture lets the background through, enough for the text to be read.** `hearth-design` gives each its opacity over `bgBase`. A test computes the contrast of `textPrimary` on the brightest place of every picture, averaged over the width of the stroke of a letter, and refuses less than 4.5:1 (WCAG 2, level AA). All the text and icons over the picture are therefore `textPrimary`, the battery included: its shape and its notice tell that it is low. A tile without art and an empty slot are opaque.
- **The pictures are files that the image installs**, as the avatars are, and not a choice of the player's own. Their sources and licences are in [assets.md](../design/assets.md#themes).

## Alternatives rejected

- **The picture behind every screen.** The library and Settings would need a veil so dark that little of the picture would be left, or panels under every list, which is another layout.
- **One opacity for all the pictures.** The brightest one would decide for all, and dark pictures would nearly vanish.
- **A shadow or a gradient under the text.** Nothing in Hearth casts a shadow, and a gradient at each edge darkens the picture where it shows most, since the tiles hide its middle.
- **Colours that follow the picture**, as Android's do. The contrast of every pair of colours would depend on the picture, and focus, which is white, would lose its one look.
- **Sounds for each theme.** The sounds tell what a press did. They are the same for everyone on the console, whoever plays.
- **A picture of the player's own**, from a drive. It needs a way to choose and crop with a controller, and an opacity computed on the console. Nothing here prevents it later.
- **The theme in `settings.toml`, by profile id.** The file would refer to rows of a database that profiles leave without it ([0029](0029-player-profiles.md#alternatives-rejected)).

## Consequences

- The image grows by 4 MB. Home holds one picture, at the size of the screen up to 1440 lines, those of the files: 5 MB decoded at 1280x800, 8 MB at 1080p, 15 MB on a 2160-line screen. Like the covers of Home, it stays during a game, so that Home shows at once. The flat theme costs nothing.
- The [design system](../design/design-system.md#colour) no longer has a single background: a test of the pixels of Home sets its theme.
- A new picture comes with its licence, its opacity and its name in the interface's languages.

## What would change it

Players who ask for their own pictures, or for the picture on every screen; a high-contrast setting, which would turn the picture off.
