# The achievements that an engine watches

An engine whose manifest has the placeholder `{achievements}`
([engines and game units](engine-manifest.md)) gets there the absolute path of
a file, or `none` when there is nothing to watch: achievements are off for the
profile, the game has none, or all are unlocked
([ADR 0090](../docs/adr/0090-achievements.md)). `hearth-emu` takes it as
`--achievements`.

```toml
format = 1

[[achievement]]
id = 4021
condition = "0xH0010=1.10._0xH0011>=d0xH0011"
```

| Key | Type | Meaning |
|---|---|---|
| `format` | integer | `1`. The engine watches nothing in a file of another format, and logs it. |
| `achievement` | array of tables | Those the profile has not unlocked, in any order. |
| `id` | integer, 1 to 4294967295 | Names the achievement in what the engine reports. |
| `condition` | string | When it is unlocked, in the [language of `rcheevos`](https://docs.retroachievements.org/developer-docs/condition-syntax.html), over the memory of the console as RetroAchievements numbers it. |

The file does not change while the game is open. A file that cannot be read, a
condition that does not parse, or one about memory that the core does not show,
is logged and never keeps a game from starting: the others are watched.

The engine evaluates the conditions after each frame that it emulates, not
while it is paused. It reports what happened in the properties `Unlocked` and
`Progress` of [`org.hearth.Game1`](dbus/org.hearth.Game1.xml).
