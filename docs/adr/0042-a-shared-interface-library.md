# 0042: Hearth's interface library is shared from its repository

Status: accepted (2026-12-23), amended (2026-12-23: the on-screen keyboard is in the library; 2026-12-25: a program without Qt uses part of it, and the applications for films, books and music share a base of their own). Amends [0035](0035-on-screen-keyboard.md).

## Context
A second program draws Hearth's interface: a films and TV app, in a repository of its own. It is an app in the sense of [0041](0041-recipes.md), built with the same tools as the shell (Rust, Qt Quick, cxx-qt), and has to look and answer like the console around it. Copies of the shell's components would drift apart at the first correction.

Half of the answer exists: the crate `hearth-design` holds the QML module `Hearth.Design`, with the colours, sizes, icons, button glyphs and sounds. The components drawn with them were in the shell, and three things tied the common ones to it: the enums of the controller's buttons and of their labels, a property of `RowList` that nothing read, and imports.

## Decision
- **The library is `hearth-design`, in this repository.** The shell uses it by path. Another program depends on it by git, at a commit of `main` (`rev`), and compiles it in: the console and the app share no file at run time, and neither waits for the other to change.
- **No stable interface is promised.** A change here adapts the shell in the same PR. The app takes it when it moves its commit, and adapts then.
- **A component enters when a second program uses it**, as it is, in a PR that only moves it. It knows nothing of the shell: no `Hearth.Shell`, no text of its own, its state given by properties. First: `UiText`, `RowList`, `HintBar`, `ControllerGlyph` and `ControllerGlyphs`, `CrossFade`, `Pages` and `Motion`, with the enums, now `Controller`. For the recovery client ([0015](0015-text-is-a-client-surface.md)): the focus and press feedback (`Lift`, `Nudge`), `RowFrame`, `PillButton`, the dialog (`DialogLayer`, `DialogCard`, `DialogButtons`) and `BootScene`. For the film application: `Spinner`. For the boxes application: `Toggle`. For the fields of the applications: the on-screen keyboard. The other buttons and rows of the shell follow with the screens of the app that need them. An icon enters in the same way.
- **What only the applications for films, books and music share is in their repository.** They stay separate programs for the player, and are written in one, `hearth-cinema`, so that nothing is written twice. Its crate `hearth-kit` has what needs no Qt: files, notes, drives, media servers. `hearth-kit-ui` has what they draw over this library: cards, rows, settings, upright windows, touch, and what a program needs on Android. Neither is of use to the shell. A component of theirs comes here when the shell needs it too. The words that the applications and Hearth have in common are in its `docs/interface.md`: the same action has the same name and the same button everywhere, and those of Hearth come first.
- **What stays apart.**
  - Controller input: the shell gets actions from the compositor, an app reads the controller itself. The apps share how in a crate of their own, `hearth-controller`, since a second one reads them in the same way: which presses count, what each button does, and the labels printed on it. An app names the buttons that it uses.
  - Playing the sounds, until the app has some.
  - The translations: the build step and the check have a crate of their own, `hearth-linguist` ([0030](0030-interface-translations.md)).
- **The on-screen keyboard is in the library**: its state in Rust, `text_entry`, with the direction and the repeat of a held button, `navigation`; `TextEntryView`, which gives it to QML, and the components `Keyboard`, `KeyboardKey`, `EntryField`, `KeyGlyph` and `FocusRing`. An app that draws its interface with the library asks for text on a screen of its own, as the shell does, with no request to the console: it types the same way on any Linux computer, and a key answers in the frame that follows, with no Wayland round trip. The program gives the state its presses, fingers and keys, and gives the view the words of the keys and their spoken names. A program that does not use `text_entry` still gets the shell's keyboard over it ([0041](0041-recipes.md)).
- **A program without Qt has the parts that do not need it.** The application for e-readers draws its own pages: it is to run from one small file, beside the system of a device with 512 MB of memory. With the feature `qt` left out, the crate builds without Qt or C++, and has all but the QML module and what converts to the types of Qt. Such a program gives `text_entry` a view of its own, from the same state as `TextEntryView`. The feature is on by default.
- **The program gives the settings.** It must set `uiScale`, 1 being Standard, and the button labels, `Controller.Position` when it does not know them, `Controller.Remote` for the remote of a television; `Motion.reduced` is false unless set. So an app also runs without the console. What the console tells an app of the player's settings belongs to the recipe: [0041](0041-recipes.md) gives it the language, the interface size, reduced motion and the button labels.
- **An app brings its own Qt**, 6.8 or later, and the typeface Manrope, which the library names and does not hold: 0041 promises neither. It promises fonts for the languages of Hearth's interface, so an app brings one only for other scripts.
- **Licences.** The crate is GPL-3.0-or-later, so a program that links it is distributed under terms compatible with it. The program also carries the notices of the assets it takes in: Phosphor (MIT), Kenney's glyphs (CC0-1.0), Click & Chime (CC0-1.0) and the Material sounds (CC-BY-4.0), each with its licence in `crates/hearth-design/assets/`, and those of what it ships beside them: Qt (LGPLv3) and the fonts (Manrope is under the OFL-1.1).

## Alternatives rejected
- **A repository of its own.** A change to a component almost always comes with the shell's: two PRs and a version bump for each, while the captures and the text checks that judge the component are here.
- **A published package with versions.** It promises an interface to users the library does not have.
- **A QML module installed in the image.** The app would depend on the version of the console, and would not run elsewhere.
- **A repository for each of these applications**, as planned at first: the shared base would need one more, with a version to move in each application at every correction.
- **Moving every general component now.** They would take the shape of the shell alone, with no second use to correct it.

## Consequences
- The applications for films and books are released apart, each with its own version, from the same repository. The one for music has no release yet, and is to follow them.
- The app clones this repository to build, and uses the same minor version of cxx-qt.
- A program outside the workspace was built against the branch from a git address, and showed the moved components with Qt 6.8.3 (offscreen, without a GPU). Unverified: such a program run from a recipe on the console.

## What would change it
A third program with a rhythm of its own, or changes to the library that mostly no longer touch the shell.
