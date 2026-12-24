# On-screen keyboard

One keyboard for touch and controller, drawn by the shell ([ADR 0035](../adr/0035-on-screen-keyboard.md)) and, for their own fields, by the applications made with the interface library ([ADR 0042](../adr/0042-a-shared-interface-library.md)). It shows on one screen, text entry, which any screen opens to ask for a line of text. It also shows alone over a program ([Over a program](#over-a-program)).

Three rules decide the rest:

1. **A key answers at once.** It types when it is pressed, not when it is released, and the first frame after the press shows both the key pressed and the character.
2. **The controller goes from key to key.** It has a focused key and a button for each frequent key; there is no cursor.
3. **Nothing falls between two keys.** Every point of the keyboard belongs to a key.

## Text entry

Template T8 ([templates.md](templates.md#templates)). A screen opens it with a request and gets the text back, or nothing.

| Part of the request | Meaning |
|---|---|
| Title | What is asked: "Name", "Password". In the status bar's title place |
| Message | Optional, one line above the field: "Wrong password". Built with the first screen that needs it |
| Starting text | The caret starts at its end |
| Kind | Name: the first letter is a capital, spaces at both ends are dropped. Text: taken as typed. Password: as typed, and hidden. Address: as typed, on a keyboard without a space |
| Length | The least, in characters, and the most, in characters or in bytes of UTF-8 |
| Characters | Any, printable ASCII only, or the same without the space |

- **Done** gives the text back and closes the screen. While the text is too short, Done is greyed and the line under the field says why: "At least 8 characters"; "Enter a name" for an empty name.
- **B** closes the screen, asks nothing and gives nothing back: the text that was there before stays. For a finger, a Cancel button stands at the left of the field while touch was the last to act.
- A character that the length or the allowed characters refuse is not typed: the field nudges and the boundary sound plays.
- HOME goes home, which ends the entry with nothing, as B does. Quick access, sleep and system events behave as on any screen: the text, the caret and the focused key are there on return. Leaving the screen that asked, for a game or for Home, cancels, as does a shutdown.
- **Password.** Each character shows as a dot, the one just typed for `passwordReveal` first. The key with an eye shows the whole text, and hides it again.

## Keys

Twelve columns and five rows. A wide key covers several columns.

| Row | Keys, with their width in columns when it is not 1 |
|---|---|
| 1 | 1 2 3 4 5 6 7 8 9 0, Backspace (2) |
| 2 | q w e r t y u i o p - _ |
| 3 | a s d f g h j k l ' @ / |
| 4 | Shift (2), z x c v b n m , . ! |
| 5 | Symbols (2), Arrangement (2), Space (4), Left, Right, Done (2) |

A password takes the last column of Space for the eye. A web address holds no space: its key types ":" instead, and so does Y.

The symbols page replaces rows 2 to 4, and its key then reads "abc":

| Row | Keys |
|---|---|
| 2 | ! " # $ % & ( ) = ? + * |
| 3 | : ; < > [ ] { } \ &#124; ~ ^ |
| 4 | - _ ' @ / , . &#96; € £ ¥ ° |

Together the pages hold every printable ASCII character.

- **Shift** goes from off to one capital, to capitals until pressed again, to off. One capital ends with the next letter. The key's arrow is outlined, then filled, then underlined on a key that stays lit. For a name the capital comes back when the text is empty again, unless Shift was turned off there. The symbols page has no Shift: L2 there is a boundary.
- **Letter variants.** A letter held for the repeat delay ([Navigation repeat](interaction.md#navigation-repeat)) opens a row of its accented forms over it, itself first. It has typed the plain letter already; choosing a form replaces it. Where only printable ASCII is allowed, no letter has forms; a form that would break the length in bytes is left out. The forms keep the letter's case. The rest of the keyboard dims under them.

| Letter | Forms |
|---|---|
| a | à â ä á ã å æ |
| c | ç |
| e | é è ê ë |
| i | î ï í ì |
| n | ñ |
| o | ô ö ó ò õ ø œ |
| s | ß |
| u | ù û ü ú |
| y | ÿ ý |

- Backspace, Left and Right repeat while held, with the curve of the navigation repeat. No other key repeats. Of several keys held, only the last pressed repeats or opens its forms.
- A character that the request does not allow is greyed. Control characters, line breaks and the characters that change the direction of the text are never allowed.
- **Arrangement of the letters.** At first the one that players of the interface's language know. The Arrangement key reads its name and goes to the next one; the letters change at once and the text stays. The console keeps the choice, for every text and every player, until it is back on the language's own; the arrangement then follows the language again. Settings > Language and region > Keyboard layout is the same setting ([content.md](content.md#language-and-region)). All hold the same characters; the digits, the symbols and every other key stay where they are. The table above is QWERTY.

| Arrangement | Languages | Row 2 | Row 3 | Row 4, after Shift |
|---|---|---|---|---|
| QWERTY | English, and every other but French | q w e r t y u i o p - _ | a s d f g h j k l ' @ / | z x c v b n m , . ! |
| AZERTY | French | a z e r t y u i o p - _ | q s d f g h j k l m ' @ | w x c v b n / , . ! |
| QWERTZ | None: chosen by the player | q w e r t z u i o p - _ | a s d f g h j k l ' @ / | y x c v b n m , . ! |

## Controller

| Button | Does |
|---|---|
| D-pad, stick | Moves the focus to the next key, with the navigation repeat; nothing wraps. Up and down keep to the column the move started from, across wide keys |
| A | Presses the focused key; held on a letter, opens its variants |
| X (`context`) | Backspace |
| Y (`action`) | Space, or ":" in an address |
| L1, R1 | Caret left, right |
| L2 | Shift |
| R2 | Symbols, letters |
| ≡ (`option`) | Done |
| B | Cancel |

In the row of variants, left and right choose, A takes the form, B closes the row and keeps the plain letter; its hint then reads "Back". The other buttons are boundaries. Releasing the A that opened the row does nothing.

The focus starts on "g", the middle of the keyboard. The keys that have a button show its glyph and the focused key shows what A types, so the hint bar holds B alone, and "Hold for accents" with A before it while the focused letter has variants that the text can take: B keeps its place as the focus crosses the letters. Every key and every variant can be reached with the directions and A. On the remote of a television, which an app can be driven with, no key has a glyph. The glyphs and the focused key show while a controller was the last to act, and leave at the first touch. After a touch, the first direction or A only brings the focused key back. The ring leaves while the focused key is held, which shows the press.

## Touch

- The finger's position goes to the key under it, or the nearest one. The key is drawn pressed (`focusFill`, `textOnFocus`) without a transition, and fades back in `durationFast` when the finger lifts.
- Several fingers type at once, each its own key, in the order they land.
- A finger that slides changes nothing, except on a row of variants, where it chooses the form it is over; lifting takes it. A finger that lands elsewhere closes the row and types.
- A touch on the field puts the caret at the nearest character.
- A cancelled touch ([ADR 0035](../adr/0035-on-screen-keyboard.md)) releases the key; what it typed stays.

## Keyboard with keys

A connected keyboard types into the field: characters, Backspace, Delete, left and right for the caret, Home, End, Enter for Done and Escape for Cancel, also over a row of variants. Letters keep the case that keyboard gives them. Up and down do nothing.

## Sizes

The sizes of the keyboard and the field are in [design-system.md](design-system.md#sizes), their look in its [components](design-system.md#components).

On a 7-inch 1280x800 panel a key's share is 11.6 by 9.1 mm. A fingertip needs about 9 mm.

`passwordReveal` is 1000 ms, a timer of the Rust state.

## Latency

| From | To | Budget |
|---|---|---|
| The touch reaches the shell | The shell submits the frame with the key and the character | One refresh, 16.7 ms at 60 Hz |
| The touch reaches the compositor | The end of the refresh that shows that frame | Three refreshes, 50 ms at 60 Hz |

The same holds for a controller's press. `cargo xtask text-entry` types by touch and by controller on the assembled compositor and shell, each press from rest, and takes both spans from the Wayland messages; the second counts a whole refresh after the frame is composited. CI has no graphics processor. Most of the time measured is the software rendering of the shell, so the first budget, meant for a console, does not hold there; CI checks the second, for the median press at 1280x800. Measured on a 4-core cloud machine, median of 7 or 8 presses:

| Output | Touch to submission | Touch to output | Button to submission | Button to output |
|---|---|---|---|---|
| 1280x800 | 19.7 ms | 39.7 ms | 20.2 ms | 40.7 ms |
| 1024x768 | 18.7 ms | 38.7 ms | 18.7 ms | 38.7 ms |
| 1920x1080 | 27.9 ms | 48.7 ms | 25.9 ms | 46.7 ms |
| 2560x1080 | 30.0 ms | 53.7 ms | 39.9 ms | 62.7 ms |

Two choices serve it. The keyboard draws its three faces (small letters, capitals, symbols) once for a kind of text, when text entry opens, and only shows another when Shift or Symbols is pressed: laying out the characters again took 40 ms. A change of arrangement replaces only the characters that move. The screens of Home, Profiles, Settings, the first boot and the options panel are not drawn while text entry covers them.

What a real touch panel, controller and display add is [unproven](../../ARCHITECTURE.md#unproven-until-real-hardware).

## Over a program

The player opens the keyboard from quick access (Keyboard) over a PC game, or a game or an app from a recipe, which goes on running ([ADR 0035](../adr/0035-on-screen-keyboard.md)). It has no field of its own: the text shows in the program. The keys, buttons and touch are those above, except that:

- An **Enter** key takes the place of Done, and ≡ presses it. The keyboard stays open.
- A key with two arrows, in the place of the eye of a password, moves the keyboard to the **other side** of the screen, off a field that it hides. It opens at the bottom first, then where it was last, until the program ends.
- **B** closes it, with the hint "Close"; for a finger, a Close button stands under the keys while touch was the last to act. A finger beside the panel touches the program.
- Quick access, sleep and system events behave as over a program without a keyboard, and the keyboard is there on return. HOME closes it, since it leaves the program, as does the end of the program.

An app whose recipe has `keyboard = "on-request"` opens it itself when the player chooses a field, and closes it when there is none any more. Once the player has closed it, it stays closed until the app asks again; a field that is there when the focus comes back, as after quick access, does not count ([ADR 0041](../adr/0041-recipes.md#what-an-app-can-be-told)).
