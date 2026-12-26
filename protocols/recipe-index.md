# Indexes of recipes

An `index.toml` lists the [recipes](recipe.md) that one place publishes, in a
directory on a web server or on a drive. `hearth-recipe` reads it.
[ADR 0041](../docs/adr/0041-recipes.md#sources) describes the catalogues that a
player adds, and [ADR 0052](../docs/adr/0052-hearths-own-apps.md) the list of
Hearth's own apps, which `hearth-library` checks and keeps. No page of the
console shows one yet (Developer mode and polish).

```toml
format = 1
name = "Example recipes"

[[recipe]]
id = "example-quest"
title = { en = "Example Quest", fr = "La Quête" }
type = "game"
revision = 3
file = "example-quest.hearth-recipe"
size = 40000
sha256 = "<64 hexadecimal digits>"
```

It is in UTF-8, at most 1 MiB. A key that is not below is an error, so a key
added later raises `format`. Texts, paths, ids and inline
tables follow the rules of recipes.

| Key | Meaning |
|---|---|
| `format` | `1`. A larger number needs a newer Hearth. |
| `name` | Who publishes the recipes, as the player reads it. |
| `number` | Only in the list of Hearth's own apps: from 1, higher in each version of the list. |

Each `[[recipe]]` has:

| Key | Meaning |
|---|---|
| `id`, `title`, `type`, `revision` | Those of the recipe. No two have the same `id`. A `type` that this Hearth does not know, such as `engine` or `store` today, leaves its entry out and not the rest of the index, so a newer kind of program does not need another `format`. |
| `file` | The path of its file, from the directory of the index. |
| `size`, `sha256` | The size of that file in bytes, and its SHA-256. |

## Hearth's own apps

The list with a `number` holds apps only, whose ids all start with `hearth-`.
No other index has such an id, nor the word "Hearth" in its `name`. The console
trusts the list for its signature, not for its number: `index.toml.gpg`, beside
it, is a detached OpenPGP signature.

```sh
cargo run -p hearth-recipe-tool -- index --name Hearth --number <number> --output <directory> <directory>...
gpg --detach-sign --output <directory>/index.toml.gpg <directory>/index.toml
```
