# The charter

Read this before drawing a screen of Hearth, for the console or for one of its applications. Consistency from end to end is what makes it a console: the same page for the same need, the same button for the same action, the same word for the same thing.

1. **Start from a template.** Choose one of the twelve of [templates.md](templates.md#templates). A mockup, a specification and a pull request name the template that they use. When none fits, the template is designed first, on its own, and every screen that needs it follows.
2. **Build from the shared elements** of [design-system.md](design-system.md#components): those of `Hearth.Design`, then of `Hearth.Kit` for an application, then of `Hearth.Shell`. An element that is missing is added there, once, not imitated in a screen.
3. **Name the values.** Colours and motion come from `Tokens`, sizes from `Metrics`. `tools/design/check.py` refuses a literal one.
4. **One button, one meaning**, that of the [button grammar](navigation.md#button-grammar).
5. **Use the words that exist**: those of the shell, and those that the applications share in [interface.md](https://github.com/hearth-console/hearth-cinema/blob/main/docs/interface.md).
6. **Design the other states too**: loading, empty, failed, without a network ([States](templates.md#states)).
7. **Compare** the screen with those of the consoles and applications that players know ([Models](design-system.md#models)). Their pictures stay out of the repositories.
8. **Show it on the screens that it must hold**: at 1920x1080 and 1280x800, upright for an application on a phone, and in the layout of its own that a very small screen or electronic paper has ([Screens covered](templates.md#screens-covered)).

## A page in a browser

A page that the console serves to a phone or a computer is not a screen of Hearth, but it is seen as one. It has the colours, the sizes of type and the spaces of `Tokens` and `Metrics`, written into it by the build and never copied by hand; the typeface and the pictures come from the console, since the device may have no internet. A message has the content of a [T4 Stage](templates.md#templates), in one column: a title, one sentence, and one button at most. It uses the words of the shell, in the language of the console, and answers a finger as [Touch](interaction.md#touch) says. It has no hints, no status bar and no navigation of its own.

## The gallery

A mockup is drawn with the components that the product has, never in HTML or in an image editor: what the project owner sees is then what gets built. The gallery holds a page for the new templates, one for a state and those of the elements, with invented titles and free pictures.

```sh
cargo run -p hearth-shell --example gallery -- --out <directory>
```

To draw a mockup, copy the page of [`examples/gallery/pages`](../../crates/hearth-shell/examples/gallery/pages) that is nearest to its template to a directory outside the repository, change it, and give its path, with `--size 640x480` for another screen. A page is read when the gallery starts, so a change needs no new build. The covers need a graphics API: `QT_QPA_PLATFORM=offscreen` draws the rest without one, and `xvfb-run` with `LIBGL_ALWAYS_SOFTWARE=1` draws everything on a machine without a screen.

CI draws the gallery with each change to the code and fails on any warning, so a page cannot name a component, a value, an icon or a picture that is gone.

The pieces of the gallery that the shell does not have yet, the ActionRow and the TileMark, move to `Hearth.Shell` with its first screen that uses them.
